use super::*;

/// From the chat's oldest row, the focus walks up from the newest row on
/// screen to the first turn's line, and Enter opens that turn.
#[test]
fn the_first_turn_opens_from_the_top_by_the_keys() {
    use wire::TurnOutcome as O;
    let turns = (0..4)
        .map(|at| {
            let from = at * 3 + 1;
            let mut items = vec![prompt_item(from, &format!("prompt {at}"))];
            items.extend(replies(from + 1, from + 2));
            Turned::new(at + 1, items, O::Completed)
        })
        .collect();
    let state = turned_chat(turns);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    feed(&mut view, &state);
    view.key(
        &state,
        KeyEvent::new(KeyCode::Home, KeyModifiers::CONTROL),
        theme(),
    );
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("prompt 0"), "{screen}");
    let mut steps = 0;
    while view.focus.as_deref() != Some("turn-line:1") {
        view.move_focus(&state, true, theme());
        feed(&mut view, &state);
        steps += 1;
        assert!(steps < 20, "{:?}", view.focus);
    }
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    assert_eq!(effects, vec![ChatEffect::OpenTurn(1)]);
}

/// Each way a turn ends has its line: worked, stopped, failed with its
/// words under its answer, and ended, with the provider's exit under it or
/// nothing more to say.
#[test]
fn the_turn_line_says_how_each_turn_ended() {
    use wire::TurnOutcome as O;
    let turn = |id: u64, from: u64, outcome, ran_ms, detail, answered: bool| {
        let mut items = vec![prompt_item(from, &format!("prompt {id}"))];
        if answered {
            items.extend(replies(from + 1, from + 1));
        }
        let mut turned = Turned::new(id, items, outcome);
        turned.ran_ms = ran_ms;
        turned.detail = detail;
        if !answered {
            turned.answer.clear();
        }
        turned
    };
    let mut turns = vec![
        turn(1, 1, O::Completed, 91_000, "", true),
        turn(2, 3, O::Interrupted, 40_000, "", true),
        turn(3, 5, O::Failed, 3_000, "Invalid API key", true),
        turn(4, 7, O::Exited, 180_000, "", true),
        turn(5, 9, O::Unspecified, 2_000, "", false),
    ];
    turns[3].exit = Some(wire::IncarnationEnd::provider_exited(Some(1), None));
    let state = turned_chat(turns);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let screen = text(&draw(&mut view, &state, 0, W, 60, theme()).0);
    for words in [
        "Worked for 1m 31s ›",
        "Stopped after 40s ›",
        "Failed after 3s ›",
        "Ended after 3m ›",
        "Ended after 2s ›",
    ] {
        assert!(screen.contains(words), "{words}:\n{screen}");
    }
    // A failure's words and an exit's sit under the turn's final message.
    assert!(
        row_of(&screen, "Failed after") < row_of(&screen, "reply number 6")
            && row_of(&screen, "reply number 6") < row_of(&screen, "Invalid API key"),
        "{screen}"
    );
    assert!(
        row_of(&screen, "reply number 8") < row_of(&screen, "Claude exited: exit code 1"),
        "{screen}"
    );
}

/// A failed turn that ran steps and never answered keeps its words under
/// its line when opened, rather than under its last step, which then
/// follows the line.
#[test]
fn a_failed_turn_with_no_answer_keeps_its_words_under_its_line_when_opened() {
    let mut items = vec![prompt_item(1, "go")];
    items.push(item(2, Some("src/a.rs")));
    items.push(item(3, Some("src/b.rs")));
    let mut turned = Turned::new(1, items, wire::TurnOutcome::Failed);
    turned.detail = "Invalid API key";
    turned.answer.clear();
    let state = turned_chat(vec![turned]);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    view.fold.turns.insert(1);
    let screen = text(&draw(&mut view, &state, 0, W, 40, theme()).0);
    assert!(screen.contains("Read 2 files"), "{screen}");
    assert!(
        row_of(&screen, "Failed after") < row_of(&screen, "Invalid API key")
            && row_of(&screen, "Invalid API key") < row_of(&screen, "Read 2 files"),
        "{screen}"
    );
}

/// A command Claude described reads as its description, the command faint
/// under it; under way, its run shows only it below what the rest did, and
/// a failure the turn left keeps both lines when the run folds.
#[test]
fn a_described_command_reads_as_its_description_over_the_command() {
    use wire::claude_item::Kind as K;
    let described = |order: u64, line: &str, said: &str, state: ToolState| {
        let mut item = item(order, Some("unused"));
        item.body = wire::ClaudeItem {
            kind: Some(K::Tool(wire::ClaudeToolCall {
                name: "Bash".into(),
                state: state as i32,
                class: ToolClass::Consequential as i32,
                input: Some(interpret::tool_input(
                    "Bash",
                    "",
                    &serde_json::json!({ "command": line, "description": said }),
                    "",
                )),
                ..Default::default()
            })),
        }
        .encode_to_vec();
        item
    };
    let mut items = replies(1, 1);
    items.push(item(2, Some("src/a.rs")));
    items.push(item(3, Some("src/b.rs")));
    items.push(described(
        4,
        "timeout 900 just premerge",
        "Run the quick checks",
        ToolState::Running,
    ));
    let state = chat(items.clone());
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▸ Read 2 files"), "{screen}");
    assert!(!screen.contains("src/b.rs"), "{screen}");
    assert!(screen.contains("● Run the quick checks"), "{screen}");
    assert!(screen.contains("$ timeout 900 just premerge"), "{screen}");
    assert!(!screen.contains("Running"), "{screen}");

    // It failed and the turn ended there: the run folds and keeps it.
    items.pop();
    items.push(described(
        4,
        "timeout 900 just premerge",
        "Run the quick checks",
        ToolState::Failed,
    ));
    items.extend(replies(5, 5));
    let state = turned_chat(vec![Turned::new(1, items, wire::TurnOutcome::Completed)]);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (screen, _) = feed(&mut view, &state);
    click(&mut view, &state, &screen, "Worked for");
    // The line holds its place; at the bottom the whole turn shows.
    view.key(
        &state,
        KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL),
        theme(),
    );
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▸ Read 2 files, ran 1 command"), "{screen}");
    assert!(
        screen.contains("✗ Run the quick checks · failed"),
        "{screen}"
    );
    assert!(screen.contains("$ timeout 900 just premerge"), "{screen}");
}

/// A layout file written when a chat could show or hide its tool steps
/// still loads, its choice ignored, and saving it again drops the field.
#[test]
fn an_old_layout_files_tool_steps_are_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layout.json");
    std::fs::write(
        &path,
        r#"{"overview": true, "chats": {"01": {"folds": ["usage"], "tools": "hide", "changed_ms": 5}}}"#,
    )
    .unwrap();
    let mut layout = crate::app::Layout::load(Some(&path));
    assert!(layout.overview);
    assert_eq!(layout.chats["01"].folds, ["usage"]);
    layout.save(Some(&path));
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("tools"), "{saved}");
}

/// The layout keeps only the most recently changed chats: an agent deleted
/// elsewhere is never named to this client, so age bounds the file.
#[test]
fn the_layout_keeps_the_most_recently_changed_chats() {
    use crate::chat::pane::Section;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layout.json");
    let mut layout = crate::app::Layout::default();
    let folded: HashSet<Section> = [Section::Usage].into_iter().collect();
    for n in 0..crate::app::CHATS_KEPT + 5 {
        let id = (n as u32).to_be_bytes();
        assert!(layout.set_folds(&id, &folded));
        let key: String = id.iter().map(|b| format!("{b:02x}")).collect();
        layout.chats.get_mut(&key).unwrap().changed_ms = n as i64;
    }
    layout.save(Some(&path));
    let layout = crate::app::Layout::load(Some(&path));
    assert_eq!(layout.chats.len(), crate::app::CHATS_KEPT);
    assert!(layout.folds_of(&0u32.to_be_bytes()).is_empty());
    let newest = (crate::app::CHATS_KEPT as u32 + 4).to_be_bytes();
    assert_eq!(layout.folds_of(&newest), folded);
    let leftovers = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(leftovers, 1, "no temporary file is left beside it");
}

/// The header names the agent under one blank line, and the composer is
/// boxed.
#[test]
fn the_chat_header_names_the_agent_and_offers_the_diff_and_home() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let state = chat_in_git(replies(1, 2), Some("main"));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (screen, _) = feed(&mut view, &state);
    assert!(
        screen.lines().next().unwrap_or_default().trim().is_empty(),
        "{screen}"
    );
    let first = screen.lines().nth(1).unwrap_or_default();
    // The name, then the controls; where the chat stands is left to the
    // feed while nothing is wrong.
    assert!(first.trim_start().starts_with("worker"), "{screen}");
    assert!(
        first.contains("[Diff +42 −7]") && first.contains("[Home]"),
        "{screen}"
    );
    assert!(!first.contains("idle"), "{screen}");
    // The composer is boxed and the keys sit one blank line under it.
    let lines: Vec<&str> = screen.lines().collect();
    let edge = lines
        .iter()
        .rposition(|line| line.contains('╯'))
        .expect(&screen);
    assert!(lines[edge + 1].trim().is_empty(), "{screen}");
    assert!(lines[edge + 2].contains("ctrl+a more"), "{screen}");
    // [Home] goes home.
    let column = first.find("[Home]").expect(&screen);
    let column = first[..column].chars().count() as u16 + 1;
    let effects = view.mouse(
        &state,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row: 1,
            modifiers: KeyModifiers::NONE,
        },
        theme(),
    );
    assert!(matches!(effects.as_slice(), [ChatEffect::Home]));
}

/// A chat like `chat` whose agent works on a branch with changes, with
/// `base` as the branch it left.
pub(super) fn chat_in_git(items: Vec<Item>, base: Option<&str>) -> SessionState {
    let totals = |files, added, removed| wire::ChangeTotals {
        files,
        added,
        removed,
    };
    let mut agent = fixtures::agent(Kind::Claude);
    agent.status_mut().git = Some(wire::Git {
        checkout: None,
        branch: Some("topic".into()),
        base_branch: base.map(str::to_owned),
        uncommitted: Some(totals(2, 42, 7)),
        on_branch: Some(totals(5, 120, 30)),
    });
    let mut state = SessionState::new(agent, crate::chat::layout::CAP as usize);
    state.update(Msg::Connection(ui_state::Connection::Live));
    state.update(snapshot(Phase::Idle, vec![], vec![]));
    for item in items {
        state.update(event(session_event::Of::Item(item)));
    }
    state.update(caught_up(0));
    state
}

/// The header counts the comparison the person chose, from the agent's
/// row: uncommitted changes, or everything since the branch left its base.
#[test]
fn the_header_counts_the_comparison_chosen() {
    let state = chat_in_git(replies(1, 2), Some("main"));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let header = |view: &mut ChatView| feed(view, &state).0.lines().nth(1).unwrap().to_owned();
    assert!(header(&mut view).contains("[Diff +42 −7]"));
    assert!(view.switch_comparison(&state));
    assert!(header(&mut view).contains("[Diff vs main +120 −30]"));
    assert!(view.switch_comparison(&state));
    assert!(header(&mut view).contains("[Diff +42 −7]"));

    // With no base branch there is nothing to count the branch against.
    let state = chat_in_git(replies(1, 2), None);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    assert!(!view.switch_comparison(&state));
    assert_eq!(view.comparison, crate::chat::Comparison::Uncommitted);
}

/// The overview fetches the changed files, without a patch, only while it
/// shows: once per comparison, and again when the row's totals move.
#[test]
fn the_overview_fetches_its_changed_files_once_per_comparison_and_totals() {
    use wire::get_changes_request::Base;

    use crate::chat::Comparison;
    let mut state = chat_in_git(replies(1, 2), Some("main"));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    assert!(view.wants_changes(&state).is_none(), "the pane is closed");

    view.open_pane();
    let (key, base) = view.wants_changes(&state).expect("asked on opening");
    assert_eq!(key.comparison, Comparison::Uncommitted);
    assert!(
        matches!(base, Some(Base::Head(_))),
        "the uncommitted work alone"
    );
    assert!(view.wants_changes(&state).is_none(), "asked once");

    assert!(view.switch_comparison(&state));
    let (key, base) = view.wants_changes(&state).expect("asked for the branch");
    assert_eq!(key.comparison, Comparison::OnBranch);
    assert_eq!(base, None, "the host's own rule picks the branch's base");
    assert!(view.wants_changes(&state).is_none(), "asked once");

    // The host's answer names the base it used, and the header names that
    // one, not the row's.
    let changes = wire::GetChangesResponse {
        base_branch: "origin/main".into(),
        ..working_tree_changes()
    };
    view.changes_fetched(key, changes);
    let header = feed(&mut view, &state).0.lines().nth(1).unwrap().to_owned();
    assert!(
        header.contains("[Diff vs origin/main +120 −30]"),
        "{header}"
    );

    // A turn end moves the branch's totals: the list is asked for again.
    let mut agent = state.agent().clone();
    if let Some(git) = agent.status_mut().git.as_mut() {
        git.on_branch = Some(wire::ChangeTotals {
            files: 6,
            added: 130,
            removed: 30,
        });
    }
    state.update(Msg::Entry(agent));
    assert!(view.wants_changes(&state).is_some());

    // Back to the uncommitted work: asked again, once, since the list
    // shown is always the chosen comparison's.
    assert!(view.switch_comparison(&state));
    assert!(view.wants_changes(&state).is_some());
    assert!(view.wants_changes(&state).is_none());
}

/// The overview lists each running background job with its command and
/// running time, the fetched files under their folders, and every usage
/// window with its name, fullness, state and reset.
#[test]
fn the_overview_lists_jobs_files_by_folder_and_usage_windows() {
    use crate::chat::{Comparison, FetchKey};
    let meter = |used_percent, state: wire::UsageState| {
        Some(wire::UsageMeter {
            used_percent,
            resets_at_ms: None,
            state: state as i32,
            used_unknown: false,
        })
    };
    let jobs = wire::BackgroundJobs {
        known: true,
        jobs: vec![wire::BackgroundJob {
            item_key: "k2".into(),
            command: "npm run dev".into(),
            started_at_ms: 0,
            ..Default::default()
        }],
    };
    let body = wire::ClaudeSnapshot {
        usage: Some(wire::ClaudeUsage {
            state: wire::UsageState::NearLimit as i32,
            windows: vec![
                wire::ClaudeUsageWindow {
                    limit: wire::Limit::FiveHour as i32,
                    meter: meter(91.0, wire::UsageState::NearLimit),
                    ..Default::default()
                },
                wire::ClaudeUsageWindow {
                    limit: wire::Limit::Weekly as i32,
                    model: Some("Fable".into()),
                    meter: meter(30.0, wire::UsageState::Ok),
                    ..Default::default()
                },
            ],
        }),
        ..Default::default()
    }
    .encode_to_vec();
    let mut state = chat_in_git(replies(1, 2), Some("main"));
    state.update(jobs_snapshot(Phase::Idle, body, jobs));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    view.open_pane();
    let file = |path: &str| wire::ChangedFile {
        path: path.into(),
        added: 1,
        ..Default::default()
    };
    view.changes_fetched(
        FetchKey {
            comparison: Comparison::Uncommitted,
            totals: None,
        },
        wire::GetChangesResponse {
            files: vec![
                file("src/b.rs"),
                file("README.md"),
                file("src/a.rs"),
                wire::ChangedFile {
                    old_path: Some("lib/c.rs".into()),
                    status: wire::FileStatus::Renamed as i32,
                    ..file("src/c.rs")
                },
            ],
            ..Default::default()
        },
    );
    let (buffer, _) = draw(&mut view, &state, 5 * 60_000, 140, 40, theme());
    let screen = text(&buffer);
    let pane: Vec<String> = screen
        .lines()
        .filter_map(|line| line.split_once('│').map(|(_, pane)| pane.trim().to_owned()))
        .filter(|line| !line.is_empty())
        .collect();
    let at = |words: &str| {
        pane.iter()
            .position(|line| line.starts_with(words))
            .unwrap_or_else(|| panic!("{words:?} not in the pane:\n{screen}"))
    };
    assert!(pane[at("npm run dev")].ends_with("5m"), "{screen}");
    // Root files first, then each folder with its files by name.
    assert!(at("README.md") < at("src/"));
    assert!(at("src/") < at("a.rs") && at("a.rs") < at("b.rs"));
    // A renamed file names where it came from.
    assert!(at("b.rs") < at("lib/c.rs \u{2192} c.rs"), "{screen}");
    assert!(pane[at("5-hour limit")].ends_with("91% used"), "{screen}");
    assert_eq!(pane[at("5-hour limit") + 1], "near");
    assert!(
        pane[at("Fable weekly limit")].ends_with("30% used"),
        "{screen}"
    );
    assert_eq!(pane[at("Fable weekly limit") + 1], "fine");
}

/// A window whose use the provider did not give reads "—" in the overview,
/// and never stands for the limit reached: the composer's edge names the
/// fullest window whose use is known.
#[test]
fn a_window_of_unknown_use_reads_a_dash_and_is_never_the_fullest() {
    let window =
        |limit: wire::Limit, name: &str, used_percent, used_unknown| wire::ClaudeUsageWindow {
            limit: limit as i32,
            provider_name: name.into(),
            meter: Some(wire::UsageMeter {
                used_percent,
                used_unknown,
                ..Default::default()
            }),
            ..Default::default()
        };
    let body = wire::ClaudeSnapshot {
        usage: Some(wire::ClaudeUsage {
            state: wire::UsageState::Blocked as i32,
            windows: vec![
                window(wire::Limit::FiveHour, "five_hour", 60.0, false),
                window(wire::Limit::Unspecified, "overage", 99.0, true),
            ],
        }),
        ..Default::default()
    }
    .encode_to_vec();
    let mut state = chat_in_git(replies(1, 2), Some("main"));
    state.update(snapshot(Phase::Idle, body, vec![]));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    view.open_pane();
    let (buffer, _) = draw(&mut view, &state, 5 * 60_000, 140, 40, theme());
    let screen = text(&buffer);
    let overage = screen
        .lines()
        .filter_map(|line| line.split_once('│').map(|(_, pane)| pane.trim()))
        .find(|line| line.starts_with("overage limit"))
        .unwrap_or_else(|| panic!("no overage window in the pane:\n{screen}"));
    assert!(overage.ends_with('—'), "{screen}");
    assert!(!screen.contains("99%"), "{screen}");
    assert!(screen.contains("5-hour limit reached"), "{screen}");
}

/// A background command reads as code; the provider's own subagent or
/// monitor, named by a description, reads as words after a tag saying
/// which it is.
#[test]
fn the_overview_tags_a_subagent_and_a_monitor_and_shows_a_command_as_code() {
    let job = |command: &str, kind: wire::BackgroundKind| wire::BackgroundJob {
        command: command.into(),
        kind: kind as i32,
        ..Default::default()
    };
    let jobs = wire::BackgroundJobs {
        known: true,
        jobs: vec![
            job("npm run dev", wire::BackgroundKind::Shell),
            job("Review the auth module", wire::BackgroundKind::Subagent),
            job("build log", wire::BackgroundKind::Monitor),
        ],
    };
    let body = wire::ClaudeSnapshot::default().encode_to_vec();
    let mut state = chat_in_git(replies(1, 2), Some("main"));
    state.update(jobs_snapshot(Phase::Idle, body, jobs));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    view.open_pane();
    let (buffer, _) = draw(&mut view, &state, 3 * 60_000, 140, 40, theme());
    let screen = text(&buffer);
    let line = |words: &str| {
        screen
            .lines()
            .filter_map(|line| line.split_once('│').map(|(_, pane)| pane.trim()))
            .find(|pane| pane.contains(words))
            .unwrap_or_else(|| panic!("{words:?} not in the pane:\n{screen}"))
            .to_owned()
    };
    assert!(line("npm run dev").starts_with("npm run dev"), "{screen}");
    assert!(
        line("Review the auth").starts_with("subagent  Review the auth module"),
        "{screen}"
    );
    assert!(
        line("build log").starts_with("monitor  build log"),
        "{screen}"
    );
    // The command in code's style, the descriptions in the text's.
    let style_of = |words: &str| {
        let (x, y) = (0..buffer.area.height)
            .flat_map(|y| (0..buffer.area.width).map(move |x| (x, y)))
            .find(|&(x, y)| {
                let row: String = (x..buffer.area.width)
                    .take(words.len())
                    .map(|x| buffer[(x, y)].symbol().to_owned())
                    .collect();
                row == words
            })
            .unwrap_or_else(|| panic!("{words:?} not drawn"));
        buffer[(x, y)].style().fg
    };
    let theme = theme();
    assert_eq!(style_of("npm run dev"), theme.code().fg);
    assert_eq!(style_of("Review the auth module"), theme.text().fg);
    assert_ne!(theme.code().fg, theme.text().fg);
}

// --- the chat: keys, the pinned prompt -------------------------------------

/// Your message at `order`, as the agent reflected it.
pub(super) fn prompt_item(order: u64, words: &str) -> Item {
    use wire::claude_item::Kind as K;
    Item {
        key: format!("k{order}"),
        order,
        revision: order,
        text: words.into(),
        kind: Kind::Claude as i32,
        body: wire::ClaudeItem {
            kind: Some(K::Prompt(wire::Prompt::default())),
        }
        .encode_to_vec(),
        at_ms: order as i64 * 1_000,
        ..Item::default()
    }
}

/// The key line: the screen's last line with anything on it.
pub(super) fn keys_of(screen: &str) -> String {
    screen
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn the_keys_under_the_composer_follow_what_is_happening() {
    let mut state = chat(replies(1, 3));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    // Idle: nothing everyone knows, and always the way to more.
    let keys = keys_of(&feed(&mut view, &state).0);
    assert!(keys.trim_end().ends_with("ctrl+a more"), "{keys}");
    assert!(!keys.contains("enter"), "{keys}");
    assert!(
        !keys.contains("attach") && !keys.contains("review"),
        "{keys}"
    );
    // Working: Enter queues, and interrupting is at hand.
    state.update(snapshot(Phase::Working, vec![], vec![]));
    let keys = keys_of(&feed(&mut view, &state).0);
    assert!(keys.contains("enter queue"), "{keys}");
    assert!(keys.contains("ctrl+x interrupt"), "{keys}");
    // Exited: Enter resumes.
    let mut exited = fixtures::agent(Kind::Claude);
    exited.lifecycle = wire::Lifecycle::Exited as i32;
    exited.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::Finished as i32,
        detail: None,
        ..Default::default()
    });
    state.update(Msg::Entry(exited));
    let keys = keys_of(&feed(&mut view, &state).0);
    assert!(keys.contains("enter resume"), "{keys}");
    assert!(keys.trim_end().ends_with("ctrl+a more"), "{keys}");
}

#[test]
fn the_prompt_of_the_turn_at_the_top_is_pinned_under_the_header() {
    let mut items = vec![prompt_item(1, "first question")];
    items.extend(replies(2, 30));
    items.push(prompt_item(31, "second question"));
    items.extend(replies(32, 60));
    // Each item carries its turn, as the interpreters file them.
    for item in &mut items {
        item.turn = if item.order < 31 { 1 } else { 2 };
    }
    let state = chat(items);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let pinned = |view: &mut ChatView, state: &SessionState| {
        let (screen, _) = feed(view, state);
        // A blank line, the header, a blank line, then the pin.
        screen.lines().nth(3).unwrap_or_default().to_owned()
    };
    // Deep in the first turn: its prompt is pinned.
    view.anchor = crate::chat::layout::Anchor::Top {
        key: "k12".into(),
        offset: 0,
    };
    let line = pinned(&mut view, &state);
    assert!(line.contains("first question"), "{line}");
    // Deep in the second: the second's.
    view.anchor = crate::chat::layout::Anchor::Top {
        key: "k45".into(),
        offset: 0,
    };
    let line = pinned(&mut view, &state);
    assert!(line.contains("second question"), "{line}");
    // Clicking the pin scrolls to the prompt itself.
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    view.mouse(
        &state,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 10,
            row: 3,
            modifiers: KeyModifiers::NONE,
        },
        theme(),
    );
    assert_eq!(
        view.anchor,
        crate::chat::layout::Anchor::Top {
            key: "k31".into(),
            offset: 0
        }
    );
    // With the prompt's own block on screen below the top, nothing is
    // pinned: it is its own landmark.
    let (screen, _) = feed(&mut view, &state);
    assert_eq!(screen.matches("second question").count(), 1, "{screen}");
}

#[test]
fn scrolled_back_offers_the_way_to_the_newest() {
    let state = chat(replies(1, 60));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    view.anchor = crate::chat::layout::Anchor::Top {
        key: "k20".into(),
        offset: 0,
    };
    let (screen, _) = feed(&mut view, &state);
    let row = screen
        .lines()
        .position(|line| line.contains("Jump to Bottom"))
        .expect(&screen);
    let line = screen.lines().nth(row).unwrap_or_default();
    let column = line.find("Jump").expect(&screen);
    let column = line[..column].chars().count() as u16;
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    view.mouse(
        &state,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row: row as u16,
            modifiers: KeyModifiers::NONE,
        },
        theme(),
    );
    assert_eq!(view.anchor, crate::chat::layout::Anchor::Bottom);
}

/// Two questions as Claude asks them: pick one, then pick several.
fn two_questions() -> ui_view::AskCard {
    let option = |label: &str| ui_view::OptionView {
        label_runs: Vec::new(),
        description_runs: Vec::new(),
        label: label.into(),
        description: String::new(),
        preview: String::new(),
        recommended: false,
    };
    let question = |header: &str, multi_select| ui_view::QuestionView {
        header_runs: Vec::new(),
        question_runs: Vec::new(),
        header: header.into(),
        question: format!("{header}?"),
        multi_select,
        options: vec![option("one"), option("two"), option("three")],
        allow_other: true,
        secret: false,
    };
    ui_view::AskCard {
        kind: Kind::Claude,
        key: "ask".into(),
        item_key: "k".into(),
        position: 1,
        count: 1,
        body: AskBody::Question(vec![
            question("Rollout", false),
            question("Platforms", true),
        ]),
        choices: vec![],
        reply_instead: false,
        stops_turn: true,
        default_to_no: false,
        state: CardState::Open,
    }
}

/// Presses `keys` on the card's box; the answer the last one sent.
pub(super) fn pressed(card: &ui_view::AskCard, keys: &[KeyEvent]) -> Option<wire::ClaudeAnswer> {
    let mut ask = crate::chat::ask::AskUi::default();
    ask.sync(card);
    let mut sent = None;
    for key in keys {
        if let crate::chat::ask::AskAction::Answer(input) = ask.box_key(card, *key) {
            sent = Some(input);
        }
    }
    let input = sent?;
    match input.decode_body() {
        Some(wire::KindInput::Claude(wire::ClaudeInput {
            of: Some(wire::claude_input::Of::Answer(answer)),
        })) => Some(answer),
        other => panic!("{other:?}"),
    }
}

pub(super) fn chars(words: &str) -> Vec<KeyEvent> {
    words.chars().map(|c| key(KeyCode::Char(c))).collect()
}

#[test]
fn a_question_is_noted_with_tab_and_the_next_skipped() {
    let card = two_questions();
    // Tab opens the first question's note; Enter answers with the
    // highlighted option and the note. On the second, Esc then ↑ reaches
    // Skip, which leaves it and goes to the review; Enter sends.
    let mut keys = vec![key(KeyCode::Down), key(KeyCode::Tab)];
    keys.extend(chars("behind the flag"));
    keys.extend([
        key(KeyCode::Enter),
        key(KeyCode::Esc),
        key(KeyCode::Up),
        key(KeyCode::Enter),
        key(KeyCode::Enter),
    ]);
    let answer = pressed(&card, &keys).expect("the review sends the answers");
    let Some(wire::claude_answer::Of::Question(answers)) = answer.of else {
        panic!("{answer:?}");
    };
    assert_eq!(
        answers.answers,
        vec![
            wire::QuestionResponse {
                selected: vec![1],
                other: None,
                note: Some("behind the flag".into()),
            },
            wire::QuestionResponse::default(),
        ]
    );
}

#[test]
fn a_question_is_replied_to_instead_with_what_was_answered_so_far() {
    let card = two_questions();
    // The first answered; on the second, Esc points at Reply instead and
    // Enter opens it to type the words.
    let mut keys = vec![key(KeyCode::Enter), key(KeyCode::Esc), key(KeyCode::Enter)];
    keys.extend(chars("let's talk first"));
    keys.push(key(KeyCode::Enter));
    let answer = pressed(&card, &keys).expect("the reply is sent");
    let Some(wire::claude_answer::Of::Reply(reply)) = answer.of else {
        panic!("{answer:?}");
    };
    assert_eq!(reply.text, "let's talk first");
    assert_eq!(
        reply.answers_so_far,
        vec![
            wire::QuestionResponse {
                selected: vec![0],
                ..Default::default()
            },
            wire::QuestionResponse::default(),
        ]
    );
}

#[test]
fn a_plan_reads_under_its_heading_and_folds_once_decided() {
    // For each kind, the plan fixture drawn while its last plan waits on
    // the person (its text in the feed, the decision in the composer's
    // box) and once it is decided (folded to its outcome).
    for (kind, name) in [(Kind::Claude, "claude"), (Kind::Codex, "codex")] {
        let frames = fixtures::frames(kind, "plans");
        let plan_card = |state: &SessionState| {
            ask_card(state).filter(|card| {
                matches!(card.body, AskBody::Plan { ref title, ref body } if title.is_some() || !body.source.is_empty())
                    && card.state == CardState::Open
            })
        };
        // The fixture's last plan: an earlier one may have been dismissed.
        let open = frames
            .iter()
            .rposition(|(_, state, _)| plan_card(state).is_some())
            .unwrap_or_else(|| panic!("{name}: no plan waits on the person"));
        let decided = frames[open..]
            .iter()
            .position(|(_, state, _)| ask_card(state).is_none())
            .map(|after| open + after)
            .unwrap_or_else(|| panic!("{name}: the plan is never decided"));
        for (at, when) in [(open, "open"), (decided, "decided")] {
            let (_, state, now) = &frames[at];
            let mut view = ChatView::new(b"agent".to_vec(), *now);
            let (buffer, _) = draw(&mut view, state, *now, W, H, theme());
            let screen = text(&buffer);
            assert!(screen.contains("Plan"), "{name} {when}:\n{screen}");
            // Open, the plan reads unfolded and its decision waits in the
            // composer's box; decided, both are gone.
            let waiting = screen.contains("▾ Plan") && screen.contains("Plan ready");
            let folded = !screen.contains("▾ Plan") && !screen.contains("Plan ready");
            assert!(
                if when == "open" { waiting } else { folded },
                "{name} {when}:\n{screen}"
            );
            // Codex proposes its plan as its turn ends, so there is no turn
            // to interrupt; Claude asks mid-turn.
            if when == "open" {
                assert_eq!(
                    screen.contains("ctrl+x interrupt"),
                    kind != Kind::Codex,
                    "{name}:\n{screen}"
                );
            }
        }
    }
}
