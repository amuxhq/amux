use super::*;

// --- the agent's review page -----------------------------------------------

mod agent_review {
    use ui_view::{ReviewCommentAt, ReviewRowOf, ReviewView};
    use wire::{AgentReview, review_edit};

    use super::*;
    use crate::chat::review::{Page, ReviewAction};

    fn press(page: &mut Page, code: KeyCode) -> ReviewAction {
        page.key(key(code))
    }

    fn type_words(page: &mut Page, words: &str) {
        for c in words.chars() {
            assert_eq!(press(page, KeyCode::Char(c)), ReviewAction::None);
        }
    }

    fn row_key(page: &Page) -> String {
        page.page().rows[page.cursor()].key.clone()
    }

    /// Steps down until the cursor is on the row `wanted` names.
    fn down_to(page: &mut Page, wanted: &str) {
        for _ in 0..200 {
            if row_key(page) == wanted {
                return;
            }
            press(page, KeyCode::Char('j'));
        }
        panic!("no row {wanted}: the cursor stopped on {}", row_key(page));
    }

    fn rows(page: &Page) -> Vec<&str> {
        page.page()
            .rows
            .iter()
            .map(|row| row.key.as_str())
            .collect()
    }

    fn screen(page: &mut Page) -> String {
        screen_of(page, H)
    }

    fn screen_of(page: &mut Page, height: u16) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(W, height)).unwrap();
        terminal
            .draw(|frame| {
                let place = crate::chat::tool::Place {
                    area: frame.area(),
                    full: true,
                    sizes: true,
                    keys: true,
                };
                page.draw(frame, place, theme())
            })
            .unwrap();
        text(terminal.backend().buffer())
    }

    fn put(action: &ReviewAction) -> &wire::ReviewPutComment {
        let ReviewAction::Edit { edits, .. } = action else {
            panic!("not an edit: {action:?}");
        };
        let [edit] = edits.as_slice() else {
            panic!("one edit: {edits:?}");
        };
        match &edit.of {
            Some(review_edit::Of::Put(put)) => put,
            other => panic!("not a put: {other:?}"),
        }
    }

    /// A range selected with `v` and the cursor becomes one comment on the
    /// snapshot's lines it covers; the editor closes once the host has it.
    #[test]
    fn a_range_of_lines_is_commented_as_one() {
        let mut page = crate::vocabulary::review_drafts_stale();
        down_to(&mut page, "l/src/store.rs/0/41");
        press(&mut page, KeyCode::Char('v'));
        press(&mut page, KeyCode::Char('j'));
        // The draft under line 41 is passed over on the way to line 42.
        down_to(&mut page, "l/src/store.rs/0/42");
        assert_eq!(press(&mut page, KeyCode::Char('c')), ReviewAction::None);
        type_words(&mut page, "log after the open, not before");
        let saved = press(&mut page, KeyCode::Enter);
        let put = put(&saved);
        let anchor = put.anchor.as_ref().expect("anchored");
        assert_eq!(anchor.commit, "9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f1e0d");
        assert_eq!(anchor.path, "src/store.rs");
        let lines = anchor.lines.expect("lines");
        assert_eq!((lines.start, lines.end), (41, 42));
        assert_eq!(put.text, "log after the open, not before");
        assert_eq!(put.id.len(), 16, "a fresh id for a new comment");
        // While the host has it the words wait; once it does they close.
        assert!(screen(&mut page).contains("saving…"));
        // Another edit's answer, a file marked read, is not its own.
        page.edited(&[], Ok(()));
        assert!(screen(&mut page).contains("saving…"));
        let id = put.id.clone();
        page.edited(&[id], Ok(()));
        assert!(!screen(&mut page).contains("log after the open"));
    }

    /// A comment that did not land keeps its words open, with why.
    #[test]
    fn a_comment_that_did_not_save_stays_open() {
        let mut page = crate::vocabulary::review_drafts_stale();
        down_to(&mut page, "l/src/store.rs/0/42");
        press(&mut page, KeyCode::Char('c'));
        type_words(&mut page, "why log here");
        let action = press(&mut page, KeyCode::Enter);
        let id = put(&action).id.clone();
        page.edited(&[id], Err("the agent's device can't be reached".into()));
        let shown = screen(&mut page);
        assert!(shown.contains("why log here"), "{shown}");
        assert!(shown.contains("not saved: the agent's device"), "{shown}");
        // Enter tries again.
        assert!(matches!(
            press(&mut page, KeyCode::Enter),
            ReviewAction::Edit { .. }
        ));
    }

    /// A file's head alone is the whole file; Enter on a draft edits it by
    /// its id, and emptied it deletes it; a sent comment is not edited.
    #[test]
    fn whole_files_drafts_and_sent_comments() {
        let mut page = crate::vocabulary::review_drafts_stale();
        page.show_file("src/store.rs", None);
        press(&mut page, KeyCode::Char('c'));
        type_words(&mut page, "split this file");
        let action = press(&mut page, KeyCode::Enter);
        let lines = put(&action).anchor.as_ref().unwrap().lines.unwrap();
        assert_eq!((lines.start, lines.end), (0, 0));
        let id = put(&action).id.clone();
        page.edited(&[id], Ok(()));

        down_to(&mut page, "c/64726166742d6f70656e");
        press(&mut page, KeyCode::Enter);
        for _ in 0.."open_with_flags creates the file.".len() {
            press(&mut page, KeyCode::Backspace);
        }
        type_words(&mut page, "it creates the file.");
        let action = press(&mut page, KeyCode::Enter);
        assert_eq!(put(&action).id, b"draft-open");
        assert!(put(&action).text.ends_with("it creates the file."));
        page.edited(&[b"draft-open".to_vec()], Ok(()));

        press(&mut page, KeyCode::Enter);
        for _ in 0..200 {
            press(&mut page, KeyCode::Backspace);
        }
        let ReviewAction::Edit { edits, .. } = press(&mut page, KeyCode::Enter) else {
            panic!("an emptied draft is deleted");
        };
        assert_eq!(
            edits[0].of,
            Some(review_edit::Of::Delete(b"draft-open".to_vec()))
        );

        let mut page = crate::vocabulary::review_since_last();
        down_to(&mut page, "c/73656e742d6f70656e");
        assert!(matches!(
            press(&mut page, KeyCode::Enter),
            ReviewAction::Notice(_)
        ));
        let ReviewAction::Edit { edits, .. } = press(&mut page, KeyCode::Char('d')) else {
            panic!("d deletes a sent comment");
        };
        assert_eq!(
            edits[0].of,
            Some(review_edit::Of::Delete(b"sent-open".to_vec()))
        );
    }

    /// The next look opens on since your last review; `s` switches to all
    /// changes, which lists every file, and back.
    #[test]
    fn s_switches_between_the_views() {
        let mut page = crate::vocabulary::review_since_last();
        assert_eq!(page.view(), ReviewView::SinceLast);
        let shown = screen(&mut page);
        assert!(shown.contains("Since main  Since last review"), "{shown}");
        assert!(shown.contains("0 of 1 read"), "{shown}");
        assert!(!rows(&page).contains(&"f/src/flags.rs"));
        press(&mut page, KeyCode::Char('s'));
        assert_eq!(page.view(), ReviewView::All);
        assert!(rows(&page).contains(&"f/src/flags.rs"));
        press(&mut page, KeyCode::Char('s'));
        assert_eq!(page.view(), ReviewView::SinceLast);

        // A file come to from Files that has not changed since is among all
        // the changes.
        page.show_file("src/flags.rs", None);
        assert_eq!(page.view(), ReviewView::All);

        // A first look has one view to show.
        let mut first = crate::vocabulary::review_drafts_stale();
        assert!(matches!(
            press(&mut first, KeyCode::Char('s')),
            ReviewAction::Notice(_)
        ));
    }

    /// A lock file starts folded; Enter on a head folds or opens it.
    #[test]
    fn files_fold_and_open() {
        let mut page = crate::vocabulary::review_drafts_stale();
        let folded = |page: &Page, path: &str| {
            page.page().rows.iter().any(|row| {
                matches!(&row.of, ReviewRowOf::File(head) if head.path == path && head.folded)
            })
        };
        assert!(folded(&page, "Cargo.lock"));
        page.show_file("Cargo.lock", None);
        press(&mut page, KeyCode::Enter);
        assert!(!folded(&page, "Cargo.lock"));
        assert!(
            page.to_fetch().contains(&"Cargo.lock".to_owned()),
            "an opened file is fetched"
        );

        page.show_file("src/store.rs", None);
        press(&mut page, KeyCode::Enter);
        assert!(folded(&page, "src/store.rs"));
        assert_eq!(
            row_key(&page),
            "f/src/store.rs",
            "the cursor stays on its head"
        );
        assert!(
            !rows(&page)
                .iter()
                .any(|key| key.starts_with("l/src/store.rs"))
        );
        press(&mut page, KeyCode::Enter);
        assert!(!folded(&page, "src/store.rs"));
    }

    fn context(action: ReviewAction) -> Vec<(u32, u32)> {
        match action {
            ReviewAction::Context(asks) => asks.iter().map(|ask| (ask.start, ask.end)).collect(),
            other => panic!("asked for no lines: {other:?}"),
        }
    }

    /// Enter on hidden lines shows twenty beside the change, or all where
    /// that leaves few. The break says it is loading, and the
    /// answer draws the lines with the one under the break where it was.
    #[test]
    fn hidden_lines_open_where_they_are() {
        let mut page = crate::vocabulary::review_drafts_stale();
        page.show_file("src/store.rs", Some(69));
        press(&mut page, KeyCode::Char('k'));
        assert_eq!(row_key(&page), "b/src/store.rs/45");
        let before = screen(&mut page);
        let line_of = |shown: &str, words: &str| {
            let at = shown.lines().position(|line| line.contains(words));
            at.unwrap_or_else(|| panic!("no {words:?} in\n{shown}"))
        };
        assert!(before.contains("24 lines"), "{before}");
        let under = line_of(&before, "Ends the store's use");
        let asked = context(press(&mut page, KeyCode::Enter));
        assert_eq!(asked, [(45, 68)], "twenty would leave four");
        assert!(screen(&mut page).contains("loading"), "it says so");

        let ask = page.asks()[0].clone();
        let answer = (asked[0].0..=asked[0].1)
            .map(|line| wire::ReviewLine {
                kind: wire::ReviewLineKind::Context as i32,
                old_line: line - 1,
                new_line: line,
                text: format!("    // line {line}"),
                runs: Vec::new(),
            })
            .collect();
        page.update(crate::vocabulary::first_look_with(vec![(ask, answer)]));
        let after = screen(&mut page);
        assert!(after.contains("68       // line 68"), "{after}");
        assert_eq!(line_of(&after, "Ends the store's use"), under, "{after}");
        // `-` goes back to only the changes.
        press(&mut page, KeyCode::Char('-'));
        assert!(!screen(&mut page).contains("// line 68"));

        // Above the first change there is more to hide, so it reads on by
        // twenty.
        page.show_file("src/store.rs", Some(38));
        press(&mut page, KeyCode::Char('k'));
        assert!(screen(&mut page).contains("37 lines"));
        assert_eq!(context(press(&mut page, KeyCode::Enter)), [(18, 37)]);
    }

    /// `x` marks the file read, which folds it, and goes to the next unread
    /// one; on a file read it takes the mark away.
    #[test]
    fn x_marks_read_and_goes_on() {
        let mut page = crate::vocabulary::review_drafts_stale();
        page.show_file("Cargo.lock", None);
        assert_eq!(
            press(&mut page, KeyCode::Char('x')),
            ReviewAction::Mark {
                path: "Cargo.lock".into(),
                read: true
            }
        );
        assert_eq!(row_key(&page), "f/src/flags.rs");

        let mut page = crate::vocabulary::review_first_look();
        press(&mut page, KeyCode::Esc);
        let shown = screen(&mut page);
        assert!(shown.contains("1 of 3 read"), "{shown}");
        assert!(
            !rows(&page)
                .iter()
                .any(|key| key.starts_with("l/src/flags.rs"))
        );
        page.show_file("src/flags.rs", None);
        assert_eq!(
            press(&mut page, KeyCode::Char('x')),
            ReviewAction::Mark {
                path: "src/flags.rs".into(),
                read: false
            }
        );
    }

    /// The map lists the files by folder, each opening to what the change
    /// touches in it, and Enter goes to the code there.
    #[test]
    fn the_map_leads_to_a_function() {
        let mut page = crate::vocabulary::review_drafts_stale();
        press(&mut page, KeyCode::Char('h'));
        let shown = screen(&mut page);
        let find = |words: &str| {
            (shown.lines().find(|line| line.contains(words)))
                .unwrap_or_else(|| panic!("no {words:?} in\n{shown}"))
        };
        assert!(find("fn close").contains("+1"), "{shown}");
        press(&mut page, KeyCode::Char('j'));
        press(&mut page, KeyCode::Char('j'));
        press(&mut page, KeyCode::Enter);
        assert_eq!(row_key(&page), "l/src/store.rs/0/71", "fn close's change");
        // The keys are the code's again.
        press(&mut page, KeyCode::Char('k'));
        assert_eq!(row_key(&page), "l/src/store.rs/69/70");
    }

    /// `/` searches the change: its files, its definitions and its lines.
    #[test]
    fn a_search_goes_to_what_it_finds() {
        let mut page = crate::vocabulary::review_search();
        let shown = screen(&mut page);
        assert!(shown.contains("struct Flags"), "{shown}");
        assert!(shown.contains("open_with_flags"), "{shown}");
        for _ in 0..3 {
            press(&mut page, KeyCode::Down);
        }
        press(&mut page, KeyCode::Enter);
        assert_eq!(row_key(&page), "l/src/store.rs/0/41");

        press(&mut page, KeyCode::Char('/'));
        type_words(&mut page, "nothing here");
        assert!(screen(&mut page).contains("Nothing matches."));
        press(&mut page, KeyCode::Esc);
        assert!(screen(&mut page).contains("Changes"));
    }

    /// The file being read keeps its head at the top, which names the
    /// function its first line on screen is in; `o` opens the whole file at
    /// the line the keys are on.
    #[test]
    fn the_head_stays_and_names_the_function() {
        let mut page = crate::vocabulary::review_drafts_stale();
        page.show_file("src/store.rs", Some(71));
        let shown = screen_of(&mut page, 14);
        let head = shown
            .lines()
            .find(|line| line.contains("src/store.rs"))
            .unwrap_or_else(|| panic!("no head:\n{shown}"));
        assert!(head.contains("impl Store › fn"), "{shown}");
        down_to(&mut page, "l/src/store.rs/0/71");
        assert_eq!(
            press(&mut page, KeyCode::Char('o')),
            ReviewAction::WholeFile {
                path: "src/store.rs".into(),
                line: Some(71)
            }
        );
    }

    /// Discarding drafts and starting over each ask first; going ahead is
    /// one edit, and starting over opens the review again after it.
    #[test]
    fn discard_drafts_and_start_over_ask_first() {
        let mut page = crate::vocabulary::review_drafts_stale();
        assert_eq!(press(&mut page, KeyCode::Char('D')), ReviewAction::None);
        assert!(screen(&mut page).contains("Discard your draft comment?"));
        assert_eq!(press(&mut page, KeyCode::Esc), ReviewAction::None);
        assert!(!screen(&mut page).contains("Discard your draft comment?"));
        press(&mut page, KeyCode::Char('D'));
        assert_eq!(
            press(&mut page, KeyCode::Enter),
            ReviewAction::Edit {
                edits: vec![wire::ReviewEdit {
                    of: Some(review_edit::Of::DiscardDrafts(wire::Empty {})),
                }],
                reopen: false,
            }
        );

        press(&mut page, KeyCode::Char('S'));
        assert!(screen(&mut page).contains("Start the review over?"));
        // Cancel is a key away, and Enter presses it there.
        press(&mut page, KeyCode::Right);
        assert_eq!(press(&mut page, KeyCode::Enter), ReviewAction::None);
        press(&mut page, KeyCode::Char('S'));
        assert_eq!(
            press(&mut page, KeyCode::Enter),
            ReviewAction::Edit {
                edits: vec![wire::ReviewEdit {
                    of: Some(review_edit::Of::StartOver(wire::Empty {})),
                }],
                reopen: true,
            }
        );

        let mut empty = crate::vocabulary::review_empty();
        assert!(matches!(
            press(&mut empty, KeyCode::Char('D')),
            ReviewAction::Notice(_)
        ));
    }

    /// The page says the tree moved, and `r` refreshes; an outdated comment
    /// opens and folds with Enter.
    #[test]
    fn refresh_and_outdated_comments() {
        let mut page = crate::vocabulary::review_drafts_stale();
        assert!(screen(&mut page).contains("Changed since you started"));
        assert_eq!(
            press(&mut page, KeyCode::Char('r')),
            ReviewAction::Open { refresh: true }
        );

        let mut page = crate::vocabulary::review_since_last();
        let outdated = |page: &Page| {
            page.page().rows.iter().find_map(|row| match &row.of {
                ReviewRowOf::Comment(comment) if comment.at == ReviewCommentAt::Outdated => {
                    Some(comment.folded)
                }
                _ => None,
            })
        };
        assert_eq!(outdated(&page), Some(true));
        down_to(&mut page, "c/73656e742d636c6f7365");
        press(&mut page, KeyCode::Enter);
        assert_eq!(outdated(&page), Some(false));
        assert!(screen(&mut page).contains("sync_all can fail"));
    }

    /// The composer's chip comes from the agent's row alone, saying how many
    /// drafts it would send; Enter sends them with the words, even with
    /// none; its ✕ asks before discarding them.
    #[test]
    fn the_chip_follows_the_row() {
        let mut state = chat(replies(1, 3));
        let mut view = ChatView::new(b"agent".to_vec(), 0);
        let (shown, _) = review_screen(&mut view, &state);
        assert!(!shown.contains("[review"), "{shown}");
        assert_eq!(view.key(&state, key(KeyCode::Enter), theme()), vec![]);

        let mut agent = state.agent().clone();
        agent.review = Some(AgentReview {
            drafts: 3,
            counter: 4,
            moved: false,
            review_id: b"review".to_vec(),
        });
        state.update(Msg::Entry(agent.clone()));
        let (shown, _) = review_screen(&mut view, &state);
        assert!(shown.contains("[review · 3 comments ✕]"), "{shown}");
        assert!(!shown.contains("written on older code"), "{shown}");
        assert_eq!(
            view.key(&state, key(KeyCode::Enter), theme()),
            vec![ChatEffect::PromptWithReview {
                text: String::new(),
                attachments: Vec::new(),
            }]
        );

        // Sent, the chip waits for the row to move, so the same drafts do
        // not go twice while the host marks them.
        let (shown, _) = review_screen(&mut view, &state);
        assert!(!shown.contains("[review"), "{shown}");
        assert_eq!(view.key(&state, key(KeyCode::Enter), theme()), vec![]);
        agent.review = Some(AgentReview {
            drafts: 3,
            counter: 5,
            moved: true,
            review_id: b"review".to_vec(),
        });
        state.update(Msg::Entry(agent.clone()));

        // The ✕ asks first.
        let (shown, _) = review_screen(&mut view, &state);
        assert!(
            shown.contains("[review · 3 comments ✕] written on older code"),
            "{shown}"
        );
        let row = shown.lines().position(|line| line.contains("✕]")).unwrap();
        let line = shown.lines().nth(row).unwrap();
        let column = crate::text::str_width(&line[..line.find('✕').unwrap()]);
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        let effects = view.mouse(
            &state,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: column as u16,
                row: row as u16,
                modifiers: KeyModifiers::NONE,
            },
            theme(),
        );
        assert!(effects.is_empty());
        let (shown, _) = review_screen(&mut view, &state);
        assert!(shown.contains("Discard your 3 draft comments?"), "{shown}");
        assert_eq!(
            view.key(&state, key(KeyCode::Enter), theme()),
            vec![ChatEffect::ReviewEdit {
                edits: vec![wire::ReviewEdit {
                    of: Some(review_edit::Of::DiscardDrafts(wire::Empty {})),
                }],
                reopen: false,
            }]
        );

        // The row's drafts gone, the chip goes with them.
        agent.review = Some(AgentReview {
            drafts: 0,
            counter: 6,
            moved: false,
            review_id: b"review".to_vec(),
        });
        state.update(Msg::Entry(agent));
        let (shown, _) = review_screen(&mut view, &state);
        assert!(!shown.contains("[review"), "{shown}");
    }

    /// Open in the chat, the page has the keys: its own back to the chat,
    /// and its asks turned into the chat's effects.
    #[test]
    fn the_page_takes_the_chats_keys_until_it_closes() {
        let state = chat(replies(1, 3));
        let mut view = ChatView::new(b"agent".to_vec(), 0);
        open_review(&mut view);
        assert_eq!(
            view.key(&state, key(KeyCode::Char('r')), theme()),
            vec![ChatEffect::ReviewOpen { refresh: true }]
        );
        let (shown, _) = review_screen(&mut view, &state);
        assert!(shown.contains("Review  Since main"), "{shown}");
        assert!(!view.opens_help(&state, key(KeyCode::Char('?'))));
        view.key(&state, key(KeyCode::Char('q')), theme());
        assert_eq!(view.tool(), None);
        let (shown, _) = review_screen(&mut view, &state);
        assert!(!shown.contains("Review  Since main"), "{shown}");
    }
}

// --- the review page -------------------------------------------------------

/// Two changed files as the agent's host lists them for an overview.
pub(super) fn working_tree_changes() -> wire::GetChangesResponse {
    use wire::{ChangedFile, FileStatus};
    wire::GetChangesResponse {
        base_commit: "3f2a1c9e0000".into(),
        files: vec![
            ChangedFile {
                path: "src/lib.rs".into(),
                added: 2,
                removed: 1,
                status: FileStatus::Changed as i32,
                language: "rust".into(),
                ..Default::default()
            },
            ChangedFile {
                path: "notes.md".into(),
                added: 1,
                status: FileStatus::Created as i32,
                language: "markdown".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

pub(super) fn review_screen(
    view: &mut ChatView,
    state: &SessionState,
) -> (String, ratatui::buffer::Buffer) {
    let (buffer, _) = draw(view, state, 0, W, H, theme());
    (text(&buffer), buffer)
}

/// The chat's review page open at `src/store.rs`, over the files of a
/// review whose drafts were written before the agent last changed code.
pub(super) fn open_review(view: &mut ChatView) {
    view.open_review_page(None);
    view.review_page = Some(crate::vocabulary::review_drafts_stale());
}

/// The words of the one comment `effects` puts on the review.
pub(super) fn put_words(effects: &[ChatEffect]) -> &str {
    use wire::review_edit;
    let [ChatEffect::ReviewEdit { edits, .. }] = effects else {
        panic!("not one review edit: {effects:?}");
    };
    match edits.as_slice() {
        [
            wire::ReviewEdit {
                of: Some(review_edit::Of::Put(put)),
            },
        ] => &put.text,
        other => panic!("not one put: {other:?}"),
    }
}

#[test]
fn a_question_mark_types_into_a_review_comment() {
    let state = chat(replies(1, 3));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let question = key(KeyCode::Char('?'));
    assert!(
        view.opens_help(&state, question),
        "the empty composer's key"
    );
    open_review(&mut view);
    view.key(&state, key(KeyCode::Char('c')), theme());
    assert!(!view.opens_help(&state, question), "the comment's key");
    typed(&mut view, &state, "why?");
    typed(&mut view, &state, " ok");
    let saved = view.key(&state, key(KeyCode::Enter), theme());
    assert_eq!(put_words(&saved), "why? ok");
}

/// A step as the feed draws it outside any run, opened or not.
fn row_text(row: &ui_view::Row, open: bool) -> String {
    crate::chat::feed::row_lines(
        row,
        &crate::chat::feed::Placement::Plain,
        open,
        &Default::default(),
        100,
        theme(),
    )
    .map(|drawn| drawn.lines)
    .unwrap_or_default()
    .iter()
    .map(|line| {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect::<String>()
    })
    .collect::<Vec<_>>()
    .join("\n")
}

pub(super) fn call_row(kind: ui_view::RowKind) -> ui_view::Row {
    ui_view::Row {
        id: "k".into(),
        order: 1,
        at_ms: 0,
        kind,
        run: None,
        placement: ui_view::Placement::Own,
        decision: None,
        attention: false,
        opens: None,
        reads: None,
        group: None,
        closing: None,
    }
}

/// A long command whose output lost its start says so above what is left,
/// so the first lines shown are not taken for the command's first.
#[test]
fn a_trimmed_commands_output_says_its_start_was_dropped() {
    use ui_view::{CallPhase, RowKind};
    let command = |output_trimmed| {
        call_row(RowKind::Command {
            command: "cargo test".into(),
            description: String::new(),
            state: CallPhase::Running,
            exit_code: None,
            output_trimmed,
            output_tail: vec!["test b ... ok".into()],
            output_lines: 0,
            duration_ms: None,
        })
    };
    let screen = row_text(&command(true), true);
    let notice = screen.find("earlier output trimmed").expect(&screen);
    assert!(notice < screen.find("test b ... ok").unwrap(), "{screen}");
    assert!(!row_text(&command(false), true).contains("trimmed"));
}

#[test]
fn a_call_row_leads_with_what_happened_to_it() {
    use ui_view::{CallPhase, Decision, DecisionView, RowKind};
    let command = |state| {
        call_row(RowKind::Command {
            command: "rm -rf target".into(),
            description: String::new(),
            state,
            exit_code: None,
            output_trimmed: false,
            output_tail: vec![],
            output_lines: 0,
            duration_ms: None,
        })
    };
    let denied = |mut row: ui_view::Row| {
        row.decision = Some(Decision {
            outcome: DecisionView::Denied,
            granted: None,
            note: Some("Use cargo clean instead".into()),
        });
        row
    };

    let mut asking = command(CallPhase::Asking);
    asking.attention = true;
    let screen = row_text(&asking, false);
    assert!(screen.contains("Wants to run rm -rf target"), "{screen}");
    assert!(!screen.contains("running"), "{screen}");

    // Announced and not started, it asks nobody: it reads as under way.
    for phase in [CallPhase::Pending, CallPhase::Running] {
        let screen = row_text(&command(phase), false);
        assert!(screen.contains("Running rm -rf target"), "{screen}");
        assert!(
            !screen.contains("running") && !screen.contains("Wants"),
            "{screen}"
        );
    }

    let screen = row_text(&denied(command(CallPhase::Denied)), false);
    assert!(screen.contains("Denied rm -rf target"), "{screen}");
    assert!(screen.contains("Use cargo clean instead"), "{screen}");
    assert!(
        !screen.contains("Ran") && !screen.contains("denied"),
        "{screen}"
    );

    let screen = row_text(
        &denied(call_row(RowKind::ToolCall {
            server: "linear".into(),
            tool: "delete_issue".into(),
            fact: "FOX-12".into(),
            state: CallPhase::Denied,
            result: String::new(),
        })),
        false,
    );
    assert!(screen.contains("Denied linear delete_issue"), "{screen}");
    assert!(
        !screen.contains("Used") && !screen.contains("denied"),
        "{screen}"
    );

    let screen = row_text(&command(CallPhase::Succeeded), false);
    assert!(screen.contains("Ran rm -rf target"), "{screen}");
}

#[test]
fn an_exited_agent_on_an_away_host_names_why_it_is_away() {
    let mut state = chat(replies(1, 3));
    let mut exited = fixtures::agent(Kind::Claude);
    exited.lifecycle = wire::Lifecycle::Exited as i32;
    exited.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::Stopped as i32,
        detail: None,
        ..Default::default()
    });
    state.update(Msg::Entry(exited));
    state.update(Msg::Host(wire::HostEntry::trusted_host(
        b"host".to_vec(),
        "desk",
        wire::trusted::Reach::Offline(wire::Offline {
            ..Default::default()
        }),
    )));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    view.reach = ui_view::Reach::Offline(ui_view::Offline::SignedOut);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(
        screen.contains("stopped · desk away · this device is signed out"),
        "{screen}"
    );
    assert!(screen.contains("Enter resumes"), "{screen}");

    // Back online, the header says how it ended.
    state.update(Msg::Host(wire::HostEntry::trusted_host(
        b"host".to_vec(),
        "desk",
        wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Unspecified)),
    )));
    view.reach = ui_view::Reach::Online(wire::RouteKind::Direct);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    // Stopped is an ordinary end: the header says stopped, and no more.
    let screen = text(&buffer);
    assert!(screen.contains("stopped"), "{screen}");
    assert!(!screen.contains("stopped · "), "{screen}");
}

#[test]
fn an_agent_that_exited_while_the_daemon_was_away_says_exited_once() {
    let mut state = chat(replies(1, 3));
    let mut exited = fixtures::agent(Kind::Claude);
    exited.lifecycle = wire::Lifecycle::Exited as i32;
    // The daemon's cause for an agent it found gone when it came back.
    exited.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::EndedWhileAway as i32,
        detail: None,
        ..Default::default()
    });
    state.update(Msg::Entry(exited.clone()));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("ended while amux was stopped"), "{screen}");
    assert!(!screen.contains("stopped · "), "{screen}");

    let mut fleet = FleetState::new();
    inventory(&mut fleet, host(b"host", "desk", Reads::Online));
    inventory(&mut fleet, wire::inventory_event::Of::Agent(exited));
    // Home lists it under Exited, which starts folded.
    let mut fleet_view = crate::home::Home::default();
    fleet_view.key(&fleet, key(KeyCode::Char('G')));
    fleet_view.key(&fleet, key(KeyCode::Enter));
    let screen = fleet_screen(&mut fleet_view, &fleet);
    let row = screen
        .lines()
        .position(|line| line.contains("worker"))
        .expect(&screen);
    let rows = screen
        .lines()
        .skip(row)
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(rows.contains("ended while amux was stopped"), "{screen}");
    assert!(!rows.contains("stopped · "), "{screen}");
}

/// A settled agent's chat says settled, which is what the person did; one
/// that failed still says why.
#[test]
fn a_settled_agents_chat_says_settled_unless_it_failed() {
    let mut state = chat(replies(1, 3));
    let mut settled = fixtures::agent(Kind::Claude);
    settled.lifecycle = wire::Lifecycle::Exited as i32;
    settled.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::Stopped as i32,
        detail: None,
        ..Default::default()
    });
    settled.filing = wire::Filing::Closed as i32;
    state.update(Msg::Entry(settled.clone()));
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    assert!(screen.contains("settled"), "{screen}");
    assert!(!screen.contains("stopped"), "{screen}");

    settled.exit = Some(wire::IncarnationEnd {
        cause: wire::ExitCause::CouldNotStart as i32,

        detail: None,
        ..Default::default()
    });
    state.update(Msg::Entry(settled));
    let (buffer, _) = draw(&mut view, &state, 0, W, H, theme());
    let screen = text(&buffer);
    // Nobody stopped it: it could not start.
    assert!(screen.contains("could not start"), "{screen}");
    assert!(!screen.contains("stopped"), "{screen}");
}

/// Thinking is never drawn, with or without a measured time.
#[test]
fn thinking_is_never_drawn() {
    use wire::claude_item::Kind as K;
    let thinking = |order: u64, at_ms: i64| Item {
        key: format!("t{order}"),
        order,
        revision: order,
        text: "weighing it".into(),
        kind: Kind::Claude as i32,
        body: wire::ClaudeItem {
            kind: Some(K::Thinking(wire::Thinking { complete: true })),
        }
        .encode_to_vec(),
        at_ms,
        ..Item::default()
    };
    let state = chat(vec![item(1, None), thinking(2, 1_000), thinking(3, 4_000)]);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("reply number 1"), "{screen}");
    assert!(!screen.contains("Thought"), "{screen}");
    assert!(!screen.contains("weighing it"), "{screen}");
}

/// "Something else" opens its field on Enter (letters move the list, as
/// j and k do), and what is typed then is the answer.
#[test]
fn enter_on_something_else_opens_its_answer() {
    let (state, at) = fixtures::frame_where(
        Kind::Claude,
        "recorded_question_every_shape",
        |state| matches!(ask_card(state).map(|card| card.body), Some(AskBody::Question(questions)) if questions.len() > 1),
    );
    let Some(AskBody::Question(questions)) = ask_card(&state).map(|card| card.body) else {
        unreachable!()
    };
    assert!(questions[0].allow_other);
    let mut view = ChatView::new(b"agent".to_vec(), at);
    for _ in 0..questions[0].options.len() {
        view.key(&state, key(KeyCode::Down), theme());
    }
    let (buffer, _) = draw(&mut view, &state, at, 120, 60, theme());
    assert!(text(&buffer).contains("Something else · enter to type"));
    view.key(&state, key(KeyCode::Enter), theme());
    typed(&mut view, &state, "fish");
    let (buffer, _) = draw(&mut view, &state, at, 120, 60, theme());
    let screen = text(&buffer);
    assert!(screen.contains("Something else: fish"), "{screen}");
}
