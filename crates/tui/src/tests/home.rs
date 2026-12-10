use super::*;

// --- home ------------------------------------------------------------------

pub(super) fn home_agent(
    id: &[u8],
    name: &str,
    phase: Phase,
    parent: Option<&[u8]>,
    activity_ms: i64,
) -> wire::inventory_event::Of {
    let mut row = agent_row(id, name, phase, parent);
    if let wire::inventory_event::Of::Agent(agent) = &mut row {
        agent.status_mut().phase_since_ms = activity_ms;
        agent.folder = "/work/amux".into();
    }
    row
}

pub(super) fn now() -> i64 {
    use client::Clock as _;
    client::SystemClock.now_ms()
}

/// A fleet on host `a`: a family whose child needs you, two working
/// agents, and one settled two days ago.
pub(super) fn home_fleet() -> FleetState {
    let now = now();
    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"a", "studio", Reads::Online));
    inventory(
        &mut fleet,
        home_agent(b"p", "planner", Phase::Idle, None, now - 60_000),
    );
    inventory(
        &mut fleet,
        home_agent(b"c", "worker", Phase::NeedsYou, Some(b"p"), now - 30_000),
    );
    inventory(
        &mut fleet,
        home_agent(b"w1", "alpha", Phase::Working, None, now - 5_000),
    );
    inventory(
        &mut fleet,
        home_agent(b"w2", "beta", Phase::Working, None, now - 9_000),
    );
    let mut archive = home_agent(b"old", "archive", Phase::Idle, None, now - 2 * 86_400_000);
    if let wire::inventory_event::Of::Agent(agent) = &mut archive {
        agent.lifecycle = wire::Lifecycle::Exited as i32;
        agent.exit = Some(wire::IncarnationEnd {
            cause: wire::ExitCause::Stopped as i32,
            detail: None,
            ..Default::default()
        });
        agent.filing = wire::Filing::Closed as i32;
    }
    inventory(&mut fleet, archive);
    inventory(
        &mut fleet,
        wire::inventory_event::Of::CaughtUp(wire::CaughtUp { revision: 0 }),
    );
    fleet
}

/// Home's place in these tests: host `a`, a folder under `~/work`.
fn home_place() -> crate::home::Place {
    crate::home::Place {
        local_host: b"a".to_vec(),
        version: String::new(),
        working_dir: "~/work/amux".into(),
    }
}

pub(super) fn new_home() -> crate::home::Home {
    crate::home::Home::new(home_place())
}

pub(super) fn home_screen(
    home: &mut crate::home::Home,
    fleet: &FleetState,
    theme: Theme,
) -> String {
    home_screen_with(home, fleet, &HashMap::new(), theme)
}

/// Home with what each agent's session says for its second line.
pub(super) fn home_screen_with(
    home: &mut crate::home::Home,
    fleet: &FleetState,
    lines: &HashMap<AgentKey, ui_view::SessionLine>,
    theme: Theme,
) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(W, H)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            home.draw(frame, area, fleet, lines, None, now(), theme);
        })
        .unwrap();
    text(terminal.backend().buffer())
}

pub(super) fn row_of(screen: &str, words: &str) -> u16 {
    screen
        .lines()
        .position(|line| line.contains(words))
        .unwrap_or_else(|| panic!("{words} is not on\n{screen}")) as u16
}

#[test]
fn home_leads_with_what_needs_you_and_folds_the_settled() {
    let fleet = home_fleet();
    let mut home = new_home();
    let screen = home_screen(&mut home, &fleet, theme());
    // The family whose child needs you is under the heading, its child
    // named on its second line; the running follow newest first; the
    // settled are folded away under their own heading.
    let heading = row_of(&screen, "Needs you 1");
    let planner = row_of(&screen, "planner");
    assert!(heading < planner, "{screen}");
    assert!(screen.contains("↳ worker"), "{screen}");
    assert!(
        row_of(&screen, "alpha") < row_of(&screen, "beta"),
        "{screen}"
    );
    assert!(
        row_of(&screen, "Needs you 1") < row_of(&screen, "Live 2"),
        "{screen}"
    );
    assert!(screen.contains("Settled 1"), "{screen}");
    assert!(!screen.contains("archive"), "{screen}");
    assert!(!screen.contains('┌'), "home has no frame: {screen}");
}

/// Home orders agents by when each last changed state: work streaming in
/// changes only a row's second line, and a turn ending moves its agent up.
#[test]
fn home_keeps_its_order_while_agents_stream_and_moves_one_whose_turn_ended() {
    let mut fleet = home_fleet();
    let mut home = new_home();
    let beta = AgentKey {
        host: b"a".to_vec(),
        agent: b"w2".to_vec(),
    };
    let step = |subject: &str| ui_view::SessionLine {
        step: Some(ui_view::ActivityLine {
            activity: ui_state::Activity {
                kind: ui_state::ActivityKind::Running { key: "call".into() },
                since_ms: 0,
                turn_since_ms: 0,
            },
            step: Some(subject.to_owned()),
            subagents: None,
        }),
        ..Default::default()
    };
    // beta streams: each step it takes shows on its second line, and it
    // stays below alpha, which changed state more recently.
    for subject in ["cargo build", "cargo test -p relay"] {
        let lines = HashMap::from([(beta.clone(), step(subject))]);
        let screen = home_screen_with(&mut home, &fleet, &lines, theme());
        assert!(
            row_of(&screen, "alpha") < row_of(&screen, "beta"),
            "{screen}"
        );
        assert_eq!(row_of(&screen, subject), row_of(&screen, "beta") + 1);
    }
    // beta's turn ends: its state changed last, so it leads.
    inventory(
        &mut fleet,
        home_agent(b"w2", "beta", Phase::Idle, None, now()),
    );
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        row_of(&screen, "beta") < row_of(&screen, "alpha"),
        "{screen}"
    );
}

#[test]
fn hovering_highlights_a_row_and_its_close_mark_asks_first() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let fleet = home_fleet();
    let mut home = new_home();
    let screen = home_screen(&mut home, &fleet, theme());
    let beta = row_of(&screen, "beta");
    let mouse = |kind, column, row| MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };
    home.mouse(&fleet, mouse(MouseEventKind::Moved, 10, beta));
    // Without a known ground the highlight is a mark and weight.
    let screen = home_screen(&mut home, &fleet, theme());
    let line = screen.lines().nth(usize::from(beta)).unwrap();
    assert!(
        line.contains('›') && line.trim_end().ends_with("[x]"),
        "{screen}"
    );
    // A key takes over from where the mouse left the highlight.
    home.key(&fleet, key(KeyCode::Char('j')));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        !screen.lines().nth(usize::from(beta)).unwrap().contains('›'),
        "{screen}"
    );
    home.key(&fleet, key(KeyCode::Char('k')));
    home_screen(&mut home, &fleet, theme());
    // The × settles, after asking; beta is working, so the window says the
    // settle cuts its turn, and Enter on the focused [Settle] confirms.
    let effects = home.mouse(
        &fleet,
        mouse(MouseEventKind::Down(MouseButton::Left), W - 5, beta),
    );
    assert!(effects.is_empty());
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("beta is working. Settling stops it now."),
        "{screen}"
    );
    let effects = home.key(&fleet, key(KeyCode::Enter));
    assert!(matches!(effects.as_slice(), [FleetEffect::Close(agent)] if agent.agent == b"w2"));
}

/// Settling an agent whose program cannot reopen its conversation ends it
/// for good, so it is asked first even with nothing under way, and says
/// so; one whose program reopens it settles at once, as a message resumes
/// it.
#[test]
fn settling_an_agent_nothing_can_resume_asks_and_says_it_ends_for_good() {
    let now = now();
    let mut fleet = FleetState::new();
    let mut providers = crate::sessions::offered_providers();
    for (id, name, resumable) in [("oneshot", "One Shot", false), ("again", "Again", true)] {
        let mut offer = crate::sessions::offered(id, name, Kind::Acp);
        offer.capabilities = Some(wire::AgentCapabilities::acp(resumable, false, false));
        providers.push(offer);
    }
    inventory(
        &mut fleet,
        wire::inventory_event::Of::Host(wire::HostEntry {
            providers,
            ..wire::HostEntry::trusted_host(
                b"a",
                "studio",
                wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
            )
        }),
    );
    for (id, name, provider) in [(&b"o1"[..], "once", "oneshot"), (b"r1", "twice", "again")] {
        let mut row = home_agent(id, name, Phase::Idle, None, now - 1_000);
        if let wire::inventory_event::Of::Agent(agent) = &mut row {
            agent.kind = Kind::Acp as i32;
            agent.provider = provider.into();
        }
        inventory(&mut fleet, row);
    }
    inventory(
        &mut fleet,
        wire::inventory_event::Of::CaughtUp(wire::CaughtUp { revision: 0 }),
    );
    let key_of = |id: &[u8]| AgentKey {
        host: b"a".to_vec(),
        agent: id.to_vec(),
    };
    let mut home = new_home();
    home_screen(&mut home, &fleet, theme());
    let effects = home.settle_from_chat(&fleet, key_of(b"r1"));
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Close(agent)] if agent.agent == b"r1"),
        "{effects:?}"
    );
    let effects = home.settle_from_chat(&fleet, key_of(b"o1"));
    assert!(effects.is_empty(), "{effects:?}");
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Settle once? It can't be resumed, so settling"),
        "{screen}"
    );
    assert!(
        screen.contains("ends its conversation for good."),
        "{screen}"
    );
    let effects = home.key(&fleet, key(KeyCode::Enter));
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Close(agent)] if agent.agent == b"o1"),
        "{effects:?}"
    );
}

/// `<leader> x` settles the chat's agent from home, and the highlight
/// lands on the top of the list, not on the row that took the settled
/// one's place as `x` on home leaves it.
#[test]
fn settling_from_a_chat_highlights_the_top_of_home() {
    let now = now();
    let mut fleet = FleetState::new();
    inventory(&mut fleet, studio_host());
    for (id, name, ago) in [
        (&b"a1"[..], "alpha", 1_000),
        (b"b1", "beta", 2_000),
        (b"g1", "gamma", 3_000),
    ] {
        inventory(
            &mut fleet,
            home_agent(id, name, Phase::Idle, None, now - ago),
        );
    }
    inventory(
        &mut fleet,
        wire::inventory_event::Of::CaughtUp(wire::CaughtUp { revision: 0 }),
    );
    let mut home = new_home();
    let screen = home_screen(&mut home, &fleet, theme());
    let mut order = ["alpha", "beta", "gamma"];
    order.sort_by_key(|name| row_of(&screen, name));
    let [top, middle, _] = order;
    let key_of = |name: &str| {
        let id: &[u8] = match name {
            "alpha" => b"a1",
            "beta" => b"b1",
            _ => b"g1",
        };
        AgentKey {
            host: b"a".to_vec(),
            agent: id.to_vec(),
        }
    };
    let settled = key_of(middle);
    // The chat had the middle agent open; closing it highlights its row.
    home.select(settled.clone());
    // Idle, so nothing is cut short: it settles without asking.
    let effects = home.settle_from_chat(&fleet, settled.clone());
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Close(agent)] if *agent == settled),
        "{effects:?}"
    );
    let mut row = home_agent(&settled.agent, middle, Phase::Idle, None, now);
    if let wire::inventory_event::Of::Agent(agent) = &mut row {
        agent.filing = wire::Filing::Closed as i32;
    }
    inventory(&mut fleet, row);
    let screen = home_screen(&mut home, &fleet, theme());
    let highlighted: Vec<&str> = screen.lines().filter(|line| line.contains('›')).collect();
    assert!(
        matches!(highlighted.as_slice(), [line] if line.contains(top)),
        "{screen}"
    );
}

#[test]
fn a_known_ground_tints_the_highlight_instead_of_marking_it() {
    let fleet = home_fleet();
    let mut home = new_home();
    let colors = crate::theme::TerminalColors {
        background: (21, 21, 21),
        foreground: (208, 208, 208),
        ansi: [(128, 128, 128); 16],
    };
    let tinted = Theme::from_terminal(colors, crate::theme::ColorMode::TrueColor);
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(W, H)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            home.draw(frame, area, &fleet, &HashMap::new(), None, now(), tinted);
        })
        .unwrap();
    let buffer = terminal.backend().buffer().clone();
    let screen = text(&buffer);
    assert!(!screen.contains('›'), "{screen}");
    let planner = row_of(&screen, "planner");
    let cell = &buffer[(W / 2, planner)];
    assert!(
        matches!(cell.bg, ratatui::style::Color::Rgb(..)),
        "the highlighted row is tinted: {:?}",
        cell.bg
    );
    // Only the highlighted row: the margins and other rows keep the
    // terminal's own ground.
    assert_eq!(buffer[(0, planner)].bg, ratatui::style::Color::Reset);
    assert_eq!(buffer[(W / 2, 0)].bg, ratatui::style::Color::Reset);
}

/// "+ New Agent" is the list's first row, so the blank line above it is the
/// one under the top line: highlighted, its tint still gets half a line on
/// both sides, as every other highlighted row does.
#[test]
fn a_highlighted_first_row_is_tinted_above_as_below() {
    let fleet = home_fleet();
    let mut home = new_home();
    let colors = crate::theme::TerminalColors {
        background: (21, 21, 21),
        foreground: (208, 208, 208),
        ansi: [(128, 128, 128); 16],
    };
    let tinted = Theme::from_terminal(colors, crate::theme::ColorMode::TrueColor);
    let draw = |home: &mut crate::home::Home| {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(W, H)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                home.draw(frame, area, &fleet, &HashMap::new(), None, now(), tinted);
            })
            .unwrap();
        text(terminal.backend().buffer())
    };
    draw(&mut home);
    home.key(&fleet, key(KeyCode::Home));
    let screen = draw(&mut home);
    let new_agent = row_of(&screen, "New Agent") as usize;
    let lines: Vec<&str> = screen.lines().collect();
    assert!(
        lines[new_agent - 1].trim().starts_with('▄')
            && lines[new_agent + 1].trim().starts_with('▀'),
        "the highlight has an edge on both sides:\n{screen}"
    );
    home.key(&fleet, key(KeyCode::Down));
    let screen = draw(&mut home);
    let lines: Vec<&str> = screen.lines().collect();
    assert!(
        !lines[new_agent - 1].contains('▄'),
        "the edge goes with the highlight:\n{screen}"
    );
}

#[test]
fn a_new_agent_starts_from_a_draft_with_its_first_prompt() {
    let fleet = home_fleet();
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("What should the new agent work on?"),
        "{screen}"
    );
    // Until the host says what Claude would start with, nothing is named.
    assert!(screen.contains("Claude · … · … │ ~/work/amux"), "{screen}");
    home.open_setup()
        .unwrap()
        .offer(b"a", "claude", &[1; 32], &claude_offer());
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Claude · Opus (high) · ask │ ~/work/amux"),
        "{screen}"
    );
    // Enter on an empty draft does nothing.
    assert!(home.key(&fleet, key(KeyCode::Enter)).is_empty());
    for c in "fix it".chars() {
        home.key(&fleet, key(KeyCode::Char(c)));
    }
    let effects = home.key(&fleet, KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL));
    assert!(
        matches!(effects.as_slice(), [FleetEffect::Start { setup, text, open: false, .. }] if text == "fix it" && setup.agent == "claude"),
        "{effects:?}"
    );
    // While it starts, keys do not edit the draft.
    home.key(&fleet, key(KeyCode::Char('x')));
    assert_eq!(home.draft.editor.text(), "fix it");
    home.started();
    assert!(home.draft.editor.is_empty());
}

/// docs/TERMINAL.md: "A new agent always shows the values it will start
/// with" on the composer's bottom edge. At 80 columns in a deep folder the
/// edge dropped the model and the permission (even one that never asks)
/// and kept the folder, so the picks were invisible until the agent ran.
/// The folder is what can be shortened; the model and permission are what
/// the person is about to start.
#[test]
fn a_new_agents_edge_keeps_its_model_and_permission_in_a_deep_folder_at_80_columns() {
    let fleet = home_fleet();
    let mut home = crate::home::Home::new(crate::home::Place {
        working_dir: "~/.local/state/amux-qa/20261011-171536/t6/.testnet/net/desk/work".into(),
        ..home_place()
    });
    home.key(&fleet, key(KeyCode::Char('n')));
    let setup = home.open_setup().unwrap();
    setup.offer(b"a", "claude", &[1; 32], &claude_offer());
    setup.pick(crate::setup::Item::Permission, "bypassPermissions");
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, H)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            home.draw(frame, area, &fleet, &HashMap::new(), None, now(), theme());
        })
        .unwrap();
    let screen = text(terminal.backend().buffer());
    let edge = screen
        .lines()
        .find(|line| line.contains("╰") && line.contains("Claude"))
        .unwrap_or_else(|| panic!("no edge on\n{screen}"));
    assert!(
        edge.contains("Opus (high)") && edge.contains("never ask"),
        "the edge names the model and the permission it will start with: {edge}"
    );
}

/// What Shift+Tab steps shows on a new agent's edge however narrow the
/// edge is: at 80 columns in a deep folder, Codex's plan mode went on with
/// nothing on the edge saying so, and the agent started planning.
#[test]
fn a_new_codex_edge_shows_the_plan_mode_shift_tab_turned_on_at_80_columns() {
    let fleet = home_fleet();
    let mut home = crate::home::Home::new(crate::home::Place {
        working_dir: "~/.local/state/amux-qa/20261013-043305/t8/.testnet/net/desk/work".into(),
        ..home_place()
    });
    home.key(&fleet, key(KeyCode::Char('n')));
    let setup = home.open_setup().unwrap();
    setup.pick(crate::setup::Item::Kind, "codex");
    setup.offer(b"a", "codex", &[2; 32], &codex_offer());
    setup.pick(crate::setup::Item::Permission, "read-only");
    let edge_of = |home: &mut crate::home::Home| {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, H)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                home.draw(frame, area, &fleet, &HashMap::new(), None, now(), theme());
            })
            .unwrap();
        let screen = text(terminal.backend().buffer());
        screen
            .lines()
            .find(|line| line.contains("╰") && line.contains("Codex"))
            .unwrap_or_else(|| panic!("no edge on\n{screen}"))
            .to_owned()
    };
    assert!(
        !edge_of(&mut home).contains("plan"),
        "{}",
        edge_of(&mut home)
    );
    home.key(&fleet, key(KeyCode::BackTab));
    let edge = edge_of(&mut home);
    assert!(
        edge.contains("plan") && edge.contains("read only"),
        "the edge does not show the plan mode Shift+Tab turned on: {edge}"
    );
    home.key(&fleet, key(KeyCode::BackTab));
    assert!(
        !edge_of(&mut home).contains("plan"),
        "{}",
        edge_of(&mut home)
    );
}

/// What a host offers for Claude, as Claude says.
pub(super) fn claude_offer() -> wire::Catalogue {
    // Claude holds plan in its permission mode, after acceptEdits.
    let plan_mode = |value: &str| wire::OfferedMode {
        plans: value == "plan",
        holds_permission: value == "plan",
        after_permission: if value == "plan" {
            "acceptEdits".into()
        } else {
            String::new()
        },
        not_planning: if value == "plan" {
            "default".into()
        } else {
            String::new()
        },
        ..Default::default()
    };
    let permission = |value: &str, display_name: &str| wire::OfferedPermission {
        value: value.into(),
        display_name: display_name.into(),
        ..Default::default()
    };
    let mode = |value: &str, display_name: &str| wire::OfferedMode {
        value: value.into(),
        display_name: display_name.into(),
        normal: value == "default",
        ..plan_mode(value)
    };
    wire::Catalogue {
        new_agent: Some(wire::AgentSettings {
            model: Some("opus".into()),
            effort: Some("high".into()),
            permission: Some("default".into()),
            ..wire::AgentSettings::default()
        }),
        models: vec![wire::OfferedModel {
            value: "opus".into(),
            display_name: "Opus".into(),
            efforts: vec!["low".into(), "medium".into(), "high".into()],
            ..Default::default()
        }],
        permissions: vec![
            wire::OfferedPermission {
                normal: true,
                ..permission("default", "Ask")
            },
            permission("acceptEdits", "Accept edits"),
            wire::OfferedPermission {
                never_asks: true,
                ..permission("bypassPermissions", "Never ask")
            },
        ],
        modes: vec![mode("default", "Normal"), mode("plan", "Plan")],
        ..Default::default()
    }
}

/// What a host offers for Codex, as its app server says.
fn codex_offer() -> wire::Catalogue {
    // Codex's plan is apart from its permission.
    let plan_mode = |value: &str| wire::OfferedMode {
        plans: value == "plan",
        not_planning: if value == "plan" {
            "default".into()
        } else {
            String::new()
        },
        ..Default::default()
    };
    let permission = |value: &str, display_name: &str| wire::OfferedPermission {
        value: value.into(),
        display_name: display_name.into(),
        ..Default::default()
    };
    let mode = |value: &str, display_name: &str| wire::OfferedMode {
        value: value.into(),
        display_name: display_name.into(),
        normal: value == "default",
        ..plan_mode(value)
    };
    wire::Catalogue {
        new_agent: Some(wire::AgentSettings {
            model: Some("gpt-6.1-sol".into()),
            effort: Some("medium".into()),
            permission: Some("default".into()),
            ..wire::AgentSettings::default()
        }),
        models: vec![
            wire::OfferedModel {
                value: "gpt-6.1-sol".into(),
                display_name: "GPT-6.1 Sol".into(),
                efforts: vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
                default_effort: Some("medium".into()),
                ..Default::default()
            },
            wire::OfferedModel {
                value: "gpt-6-mini".into(),
                display_name: "GPT-6 mini".into(),
                efforts: vec!["low".into(), "high".into()],
                default_effort: Some("low".into()),
                ..Default::default()
            },
        ],
        permissions: vec![
            permission("read-only", "Read only"),
            wire::OfferedPermission {
                normal: true,
                ..permission("default", "Ask")
            },
            permission("auto", "Auto"),
            wire::OfferedPermission {
                never_asks: true,
                ..permission("full-access", "Full access")
            },
        ],
        modes: vec![mode("default", "Normal"), mode("plan", "Plan")],
        ..Default::default()
    }
}

/// The labels of a setting's choices, "label · detail ✓" for the current.
pub(super) fn choice_words(
    home: &mut crate::home::Home,
    fleet: &FleetState,
    item: crate::setup::Item,
) -> Vec<String> {
    let setup = home.open_setup().unwrap();
    setup
        .choices(item, fleet)
        .into_iter()
        .map(|choice| {
            let mut words = choice.label;
            if !choice.detail.is_empty() {
                words.push_str(&format!(" · {}", choice.detail));
            }
            if choice.current {
                words.push_str(" ✓");
            }
            words
        })
        .collect()
}

/// A new Codex agent offers the models, efforts, permissions and modes its
/// host's catalogue lists, and Shift+Tab steps its mode.
#[test]
fn a_new_agent_offers_what_its_host_offers() {
    use crate::setup::Item;
    let fleet = home_fleet();
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    home_screen(&mut home, &fleet, theme());
    home.open_setup().unwrap().pick(Item::Kind, "codex");
    // Before the host says, a model can only be named.
    assert!(home.open_setup().unwrap().takes_typed(Item::Model));
    assert!(choice_words(&mut home, &fleet, Item::Effort).is_empty());
    // What another host offers is not this one's.
    home.open_setup()
        .unwrap()
        .offer(b"b", "codex", &[2; 32], &codex_offer());
    assert!(home.open_setup().unwrap().offered.is_none());
    home.open_setup()
        .unwrap()
        .offer(b"a", "codex", &[2; 32], &codex_offer());
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Codex · GPT-6.1 Sol (medium) · ask │ ~/work/amux"),
        "{screen}"
    );
    assert!(screen.contains("shift+tab mode"), "{screen}");
    assert!(!home.open_setup().unwrap().takes_typed(Item::Model));
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Model),
        ["GPT-6.1 Sol ✓", "GPT-6 mini"]
    );
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Effort),
        ["low", "medium ✓", "high", "xhigh"]
    );
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Permission),
        [
            "read only",
            "ask ✓",
            "auto",
            "full access · acts without asking"
        ]
    );
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Mode),
        ["normal ✓", "plan"]
    );

    // Another model starts at its own default effort.
    home.open_setup().unwrap().pick(Item::Model, "gpt-6-mini");
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Effort),
        ["low ✓", "high"]
    );
    // Shift+Tab steps the mode, which the edge names once it is not the
    // normal one.
    home.key(&fleet, key(KeyCode::BackTab));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Codex · GPT-6 mini (low) · ask · plan │"),
        "{screen}"
    );
    let request = home.open_setup().unwrap().request(b"id".to_vec(), None);
    assert_eq!(request.provider, "codex", "a Codex agent: {request:?}");
    let config = request.settings();
    // Only what the person picked is sent; the rest is the host's to decide.
    assert_eq!(
        (config.model.as_deref(), config.effort.as_deref()),
        (Some("gpt-6-mini"), None)
    );
    assert_eq!(
        (config.permission.as_deref(), config.mode.as_deref()),
        (None, Some("plan"))
    );
    assert!(request.remember_model && !request.remember_effort);
    // Another agent is another provider's catalogue, asked afresh.
    home.open_setup().unwrap().pick(Item::Kind, "claude");
    assert!(home.open_setup().unwrap().offered.is_none());
}

/// What a sibling copies from its chat is no pick of the person's; what
/// they then change is.
#[test]
fn a_siblings_copied_settings_are_not_remembered() {
    use crate::setup::{Item, Setup};
    let mut setup = Setup::defaults("~/work", b"a");
    setup.model = Some("opus".into());
    setup.effort = Some("high".into());
    let mut setup = setup.sibling("claude");
    let request = setup.request(b"id".to_vec(), None);
    assert!(!request.remember_model && !request.remember_effort);
    setup.pick(Item::Effort, "low");
    let request = setup.request(b"id".to_vec(), None);
    assert!(!request.remember_model && request.remember_effort);
}

/// Claude's Shift+Tab steps the permissions that still ask and plan in
/// one cycle, as in a chat: plan keeps the permission to go back to, and
/// stepping off it starts the agent not planning.
#[test]
fn a_new_claude_steps_the_permissions_that_still_ask() {
    let fleet = home_fleet();
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    home_screen(&mut home, &fleet, theme());
    home.open_setup()
        .unwrap()
        .offer(b"a", "claude", &[1; 32], &claude_offer());
    let mut seen = Vec::new();
    for _ in 0..4 {
        home.key(&fleet, key(KeyCode::BackTab));
        let setup = home.open_setup().unwrap();
        seen.push((setup.permission.clone(), setup.mode.clone()));
    }
    let at = |permission: &str, mode: Option<&str>| {
        (Some(permission.to_owned()), mode.map(str::to_owned))
    };
    assert_eq!(
        seen,
        [
            at("acceptEdits", None),
            at("acceptEdits", Some("plan")),
            at("default", None),
            at("acceptEdits", None),
        ]
    );
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Claude · Opus (high) · accept edits │"),
        "{screen}"
    );
    assert!(screen.contains("shift+tab permission"), "{screen}");
}

/// A provider its host says is signed out is named so where it is chosen,
/// with its host's words for signing in.
#[test]
fn a_new_agent_says_when_its_provider_is_not_signed_in() {
    use crate::setup::Item;
    let mut fleet = home_fleet();
    let mut studio = host(b"a", "studio", Reads::Online);
    if let wire::inventory_event::Of::Host(entry) = &mut studio {
        entry.providers = vec![
            offered("claude", "Claude", Kind::Claude),
            wire::ProviderOnHost {
                signed_in: Some(false),
                ..crate::sessions::hinted(
                    offered("codex", "Codex", Kind::Codex),
                    "Run codex login.",
                )
            },
        ];
    }
    inventory(&mut fleet, studio);
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    home_screen(&mut home, &fleet, theme());
    assert_eq!(
        choice_words(&mut home, &fleet, Item::Kind),
        ["Claude ✓", "Codex · not signed in · Run codex login."]
    );
    home.open_setup().unwrap().pick(Item::Kind, "codex");
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(screen.contains("Codex (not signed in) · …"), "{screen}");
}

/// A new agent can start in a new worktree, from the composer's settings,
/// and the request asks for one; a start the host refuses says why above
/// the composer and keeps what was typed.
#[test]
fn a_new_agent_asks_for_a_new_worktree_and_shows_why_a_start_failed() {
    let fleet = home_fleet();
    let ctrl_s = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
    let refused = "starting in a new worktree: the repository already has a branch named fix-it";
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    home_screen(&mut home, &fleet, theme());
    home.key(&fleet, ctrl_s);
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(screen.contains("w worktree"), "{screen}");
    home.key(&fleet, key(KeyCode::Char('w')));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("│ ~/work/amux · new worktree │"),
        "{screen}"
    );
    for c in "fix it".chars() {
        home.key(&fleet, key(KeyCode::Char(c)));
    }
    let effects = home.key(&fleet, key(KeyCode::Enter));
    let [FleetEffect::Start { setup, .. }] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert!(setup.request(b"id".to_vec(), None).new_workspace);
    assert!(home.start_failed(refused.to_owned()));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("Could not start the agent: starting in a new worktree:"),
        "{screen}"
    );
    assert!(screen.contains("fix it"), "{screen}");
    // Started again, the old reason goes; off again, the request asks for
    // none.
    home.key(&fleet, ctrl_s);
    home.key(&fleet, key(KeyCode::Char('w')));
    let effects = home.key(&fleet, key(KeyCode::Enter));
    let [FleetEffect::Start { setup, .. }] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert!(!setup.request(b"id".to_vec(), None).new_workspace);
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(!screen.contains("Could not start"), "{screen}");
    // Left meanwhile, the draft has nowhere to say it.
    home.key(&fleet, key(KeyCode::Esc));
    assert!(!home.start_failed(refused.to_owned()));
}

#[test]
fn the_filter_lives_in_the_top_line_and_narrows_the_list() {
    let fleet = home_fleet();
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('/')));
    for c in "arch".chars() {
        home.key(&fleet, key(KeyCode::Char(c)));
    }
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        // The top line sits under one blank line.
        screen.lines().nth(1).unwrap().contains("/ arch"),
        "{screen}"
    );
    // The filter looks through folded sections too.
    assert!(screen.contains("archive"), "{screen}");
    assert!(!screen.contains("alpha"), "{screen}");
    home.key(&fleet, key(KeyCode::Enter));
    home.key(&fleet, key(KeyCode::Esc));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("alpha") && !screen.contains("archive"),
        "{screen}"
    );
}

/// "Continue a chat…" shows once the host has said it has chats from
/// outside amux; picking one brings its agent and folder, the edge says
/// which chat it continues, and the agent starts on a copy of it.
#[test]
fn a_new_agent_continues_a_chat_from_outside_amux() {
    let fleet = home_fleet();
    let mut home = new_home();
    home.key(&fleet, key(KeyCode::Char('n')));
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(!screen.contains("Continue a chat"), "{screen}");
    let chat = wire::OutsideChat {
        provider: "codex".into(),
        session: "019b-harbor".into(),
        folder: "/src/harbor".into(),
        title: "Map the harbor tides".into(),
        last_active_ms: u64::try_from(now()).unwrap() - 2 * 3_600_000,
        prompts: 3,
    };
    home.take_outside(b"a", vec![chat.clone()]);
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(screen.contains("Continue a chat…"), "{screen}");

    let setup = home.open_setup().unwrap();
    let choices = setup.choices(crate::setup::Item::Continue, &fleet);
    assert_eq!(choices[0].label, "A new chat");
    assert_eq!(choices[1].label, "Map the harbor tides");
    assert!(
        choices[1].detail.contains("/src/harbor"),
        "{:?}",
        choices[1]
    );
    setup.pick(crate::setup::Item::Continue, "019b-harbor");
    assert_eq!(
        (setup.agent.as_str(), setup.folder.as_str()),
        ("codex", "/src/harbor")
    );
    let request = setup.request(b"id".to_vec(), None);
    let from = request.continue_from.expect("continues the chat");
    assert_eq!(
        (from.session.as_str(), from.when_written_to),
        ("019b-harbor", false)
    );
    let screen = home_screen(&mut home, &fleet, theme());
    assert!(
        screen.contains("continues “Map the harbor ti…”"),
        "{screen}"
    );

    // Another agent is a new chat again.
    let setup = home.open_setup().unwrap();
    setup.pick(crate::setup::Item::Kind, "claude");
    assert!(setup.continued.is_none());
    assert!(setup.request(b"id".to_vec(), None).continue_from.is_none());
}
