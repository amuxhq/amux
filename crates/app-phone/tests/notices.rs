//! Tapping a notification, and what is not notified.

use app_core::accounts::AccountsAct;
use app_core::kit::HostNews;
use app_core::terminals::TerminalsAct;
use app_core::{Act, Gone, Tool};
use app_phone::{PhoneIntent, PhonePage, SheetKind};
use wire::ByteKey;

use crate::support::on_each_phone;

#[test]
fn a_notice_opens_its_chat_over_where_they_were() {
    on_each_phone(|mut p| {
        let reading = p.agent("reading");
        let asking = p.agent("asking");
        p.open(&reading);
        let review = PhonePage::Tool(p.chat(&reading), Tool::Review);
        p.open_over(review.clone());
        p.tap_notice(&p.chat(&asking), None);
        let beneath = [PhonePage::Chat(p.chat(&reading)), review.clone()];
        assert_eq!(
            p.stack(),
            [&beneath[..], &[PhonePage::Chat(p.chat(&asking))]].concat()
        );
        p.back();
        assert_eq!(p.stack(), beneath);
    });
}

#[test]
fn a_notice_for_the_chat_on_top_moves_nothing() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let chat = p.chat(&agent);
        p.open(&agent);
        p.open_over(PhonePage::Tool(chat.clone(), Tool::Files));
        p.open_over(PhonePage::Message(chat.clone()));
        let pages = p.ids();
        p.tap_notice(&chat, None);
        assert_eq!(p.ids(), pages);
    });
}

#[test]
fn a_notice_for_a_chat_beneath_brings_it_up_once_with_its_own_pages() {
    on_each_phone(|mut p| {
        let one = p.agent("one");
        let two = p.agent("two");
        p.open(&one);
        p.tap_notice(&p.chat(&two), None);
        p.tap_notice(&p.chat(&one), None);
        let (one, two) = (p.chat(&one), p.chat(&two));
        assert_eq!(
            p.stack(),
            [PhonePage::Chat(two.clone()), PhonePage::Chat(one.clone())]
        );
        p.open_over(PhonePage::Tool(one.clone(), Tool::Review));
        p.tap_notice(&one, None);
        assert_eq!(p.stack(), [PhonePage::Chat(two), PhonePage::Chat(one)]);
    });
}

#[test]
fn a_notice_puts_new_agent_away_and_what_was_written_waits() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        p.new_agent();
        p.write_new_agent("write the report");
        p.tap_notice(&p.chat(&agent), None);
        assert!(!p.on_new_agent());
        assert_eq!(
            (p.stack(), p.sheet()),
            (vec![PhonePage::Chat(p.chat(&agent))], None)
        );
        p.new_agent();
        assert_eq!(p.new_agent_written(), "write the report");
    });
}

#[test]
fn a_notice_about_a_terminal_opens_it_over_its_chat() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let chat = p.chat(&agent);
        p.tap_notice(&chat, Some("8a770919e867"));
        // The first view of a terminal this app opens.
        let terminal = PhonePage::Tool(chat.clone(), Tool::Terminal(1));
        assert_eq!(p.stack(), [PhonePage::Chat(chat.clone()), terminal]);
        p.tap_notice(&chat, Some("8a770919e867"));
        assert_eq!(p.stack().len(), 2);
    });
}

#[test]
fn a_terminal_chosen_on_another_takes_its_place() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let chat = p.chat(&agent);
        p.tap_notice(&chat, Some("8a770919e867"));
        let ids = p.ids();
        let show = |terminal: &str| {
            let terminal = terminal.to_owned();
            Act::Terminals(chat.clone(), TerminalsAct::Show { terminal })
        };
        p.go(show("8a770919e867"));
        assert_eq!(p.ids(), ids);
        p.go(show("51c0ffee0d15"));
        let other = PhonePage::Tool(chat.clone(), Tool::Terminal(2));
        assert_eq!(p.stack(), [PhonePage::Chat(chat.clone()), other]);
        p.back();
        assert_eq!(p.stack(), [PhonePage::Chat(chat.clone())]);
    });
}

#[test]
fn a_notice_for_another_account_brings_that_account_and_only_a_tap_does() {
    on_each_phone(|mut p| {
        let mine = p.agent("mine");
        let work = p.phone.add_profile("work");
        let office = p.w.machine("office");
        p.w.pair(work, office);
        let theirs = office.agent("report");
        p.w.settle();
        p.open(&mine);
        assert_eq!(p.app.screen().pages.accounts.as_ref(), None);
        let current = |p: &crate::support::Pocket| {
            p.app
                .screen()
                .pages
                .agents
                .as_ref()
                .map(|agents| agents.profile.clone())
        };
        assert_eq!(current(&p), Some(p.profile()), "nothing moves for a push");
        p.tap_notice(&work.chat(&theirs), None);
        assert_eq!(current(&p), Some(ByteKey(work.profile())));
        assert_eq!(p.stack(), [PhonePage::Chat(work.chat(&theirs))]);
        p.w.settle();
        assert!(p.app.screen().chats.contains_key(&work.chat(&theirs)));
    });
}

#[test]
fn a_notice_for_an_agent_deleted_since_shows_the_list_and_says_so() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let chat = p.chat(&agent);
        p.studio.delete(&agent);
        p.w.settle();
        p.tap_notice(&chat, None);
        assert_eq!(p.stack(), []);
        let gone = p.frame().gone.clone().expect("it is said");
        assert_eq!(gone.why, Gone::Deleted);
    });
}

#[test]
fn a_notice_tapped_as_the_app_starts_fills_once_the_list_is_there() {
    on_each_phone(|p| {
        let mut p = p;
        let agent = p.agent("fix-login");
        let chat = p.chat(&agent);
        p.app = p.w.relaunch_with(p.app, p.config.clone());
        let notice = crate::support::notice(&chat, None);
        p.app
            .press_stale(Act::Accounts(AccountsAct::Switch(p.profile())));
        p.app.press_stale(notice);
        assert_eq!(p.stack(), [PhonePage::Chat(chat.clone())]);
        p.w.settle();
        assert_eq!(p.stack(), [PhonePage::Chat(chat.clone())]);
        assert!(p.app.screen().chats.contains_key(&chat));
    });
}

#[test]
fn only_the_chat_before_their_eyes_is_left_unnotified() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let chat = p.chat(&agent);
        p.open(&agent);
        assert_eq!(p.reading(), Some(chat.clone()));
        p.host(HostNews::Foreground(false));
        assert_eq!(p.reading(), None, "put away");
        p.host(HostNews::Foreground(true));
        p.host(HostNews::Locked(true));
        assert_eq!(p.reading(), None, "locked");
        p.host(HostNews::Locked(false));
        p.open_over(PhonePage::Tool(chat.clone(), Tool::Review));
        assert_eq!(p.reading(), None, "under another page");
        p.back();
        p.go(PhoneIntent::Accounts);
        assert_eq!(p.sheet(), Some(SheetKind::Accounts));
        assert_eq!(p.reading(), None, "under a sheet");
        p.back();
        assert_eq!(p.reading(), Some(chat));
    });
}
