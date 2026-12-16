//! Reporting a problem over a frozen copy of the screen.

use crossterm::event::{KeyCode, MouseButton, MouseEventKind};
use shot::seen::Seen;

/// Home with an agent, then the report key.
fn reporting() -> Seen {
    let mut seen = Seen::at_home();
    seen.agent("fix-login");
    seen.press('b');
    seen
}

#[test]
fn the_report_opens_over_the_screen_as_it_was() {
    let mut seen = reporting();
    let text = seen.text();
    assert!(text.contains("Report a problem"), "{text}");
    assert!(
        text.contains("fix-login"),
        "the frozen screen is under it:\n{text}"
    );
    assert!(text.contains("What went wrong?"), "{text}");
}

#[test]
fn a_drag_marks_what_it_covers() {
    let mut seen = reporting();
    let (x, y) = seen.find("fix-login").expect("the row is drawn");
    seen.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    seen.mouse(MouseEventKind::Drag(MouseButton::Left), x + 8, y + 1);
    seen.mouse(MouseEventKind::Up(MouseButton::Left), x + 8, y + 1);
    let report = seen.app.screen().pages.report.clone();
    let Some(app_core::reports::ReportView::Open(open)) = report else {
        panic!("the report is open: {report:?}");
    };
    assert_eq!(open.marks.len(), 1, "{open:?}");
    let area = &open.marks[0].area;
    assert_eq!((area.x, area.y), (f64::from(x), f64::from(y)));
    assert_eq!((area.width, area.height), (9.0, 2.0));
}

#[test]
fn the_note_and_the_frozen_screen_are_sent() {
    let mut seen = reporting();
    seen.typed("The row says nothing");
    seen.code(KeyCode::Enter);
    let sent = seen.w.sent_reports();
    assert_eq!(sent.len(), 1, "{}", seen.text());
    let frame = String::from_utf8(sent[0].files["frame.txt"].clone()).expect("text");
    assert!(frame.contains("fix-login"), "{frame}");
    assert!(
        !frame.contains("Report a problem"),
        "the screen as it was, not the report"
    );
    assert!(
        sent[0].header().contains("The row says nothing"),
        "{}",
        sent[0].header()
    );
}

#[test]
fn the_discard_prompt_handles_cancel_confirm_and_ctrl_c() {
    let mut seen = reporting();
    seen.typed("half written");
    seen.code(KeyCode::Esc);
    assert!(seen.shows("Throw away what you wrote?"), "{}", seen.text());
    // Pressing 'n' returns to writing without modifying the note or sending.
    seen.press('n');
    assert!(!seen.shows("Throw away what you wrote?"), "{}", seen.text());
    assert_eq!(
        seen.app.written(&app_core::FieldId::ReportNote).text,
        "half written"
    );
    assert!(seen.w.sent_reports().is_empty());

    // Pressing Esc again re-opens the prompt, and Esc cancels back to editing.
    seen.code(KeyCode::Esc);
    assert!(seen.shows("Throw away what you wrote?"), "{}", seen.text());
    seen.code(KeyCode::Esc);
    assert!(!seen.shows("Throw away what you wrote?"), "{}", seen.text());
    assert_eq!(
        seen.app.written(&app_core::FieldId::ReportNote).text,
        "half written"
    );

    // Pressing 'y' discards the report without submitting it.
    seen.code(KeyCode::Esc);
    assert!(seen.shows("Throw away what you wrote?"), "{}", seen.text());
    seen.press('y');
    assert!(seen.app.screen().pages.report.is_none());
    assert!(seen.w.sent_reports().is_empty());

    // Double Ctrl+C during the discard prompt quits instead of being swallowed.
    let mut seen = reporting();
    seen.typed("half written");
    seen.code(KeyCode::Esc);
    assert!(seen.shows("Throw away what you wrote?"), "{}", seen.text());
    seen.ctrl('c');
    assert!(seen.frame().quitting);
    seen.ctrl('c');
    assert!(seen.frame().ended);
}
