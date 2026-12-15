use tui::seen::Seen;

#[test]
fn home_lists_an_agent_by_its_name() {
    let mut seen = Seen::at_home();
    seen.here.agent("fix-login");
    seen.w.settle();
    let text = seen.text();
    assert!(text.contains("fix-login"), "{text}");
}
