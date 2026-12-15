//! Where a refused start leaves the person.

use app_core::kit::Kind;
use app_phone::PhonePage;

use crate::support::{Pocket, on_each_phone};

/// New Agent will begin in `api` on the computer, which is gone by the time
/// an agent is started there.
fn its_folder_goes(p: &mut Pocket) {
    p.studio.write("api/.git/HEAD", "ref: refs/heads/main\n");
    p.studio.agent_in("api-first", "~/api");
    p.w.settle();
    let home = p.studio.home();
    std::fs::rename(home.join("api"), home.join("api-moved")).unwrap();
}

#[test]
fn a_refused_start_brings_new_agent_back_as_it_was_sent() {
    on_each_phone(|mut p| {
        its_folder_goes(&mut p);
        p.new_agent();
        p.write_new_agent("fix the login");
        p.start();
        assert!(p.on_new_agent());
        assert_eq!(p.new_agent_written(), "fix the login");
        let chats = p.stack().into_iter().filter(|page| page.chat().is_some());
        assert_eq!(chats.count(), 0);
        assert_eq!(p.frame().not_made, None, "it is said on the page");
    });
}

#[test]
fn a_start_refused_while_they_are_elsewhere_leaves_them_there_and_says_so() {
    on_each_phone(|mut p| {
        let other = p.agent("other");
        its_folder_goes(&mut p);
        let made = p.w.hold_request(&p.app, Kind::CreateAgent, p.studio);
        p.new_agent();
        p.write_new_agent("fix the login");
        p.start();
        p.tap_notice(&p.chat(&other), None);
        p.w.release(made);
        p.w.settle();
        assert_eq!(p.stack(), [PhonePage::Chat(p.chat(&other))]);
        assert!(!p.on_new_agent());
        let told = p.frame().not_made.clone().expect("it is said");
        assert_eq!(told.begins, "fix the login");
        p.new_agent();
        assert_eq!(p.new_agent_written(), "fix the login");
        assert_eq!(p.frame().not_made, None);
    });
}
