//! Pages, tabs, sheets and Back.

use app_core::accounts::{AccountsAct, SignInOfferView};
use app_core::card::{AgentSetting, CardAct};
use app_core::fleet::{AgentQuestion, FleetAct};
use app_core::kit::{Kind, Offer};
use app_core::{Act, FieldId, Gone, Tool};
use app_phone::{PhoneIntent, PhonePage, SheetKind, Tab};
use app_world::Machine;
use wire::ByteKey;

use crate::support::{Pocket, on_each_phone};

fn review(pocket: &Pocket, agent: &ui_state::AgentKey) -> PhonePage {
    PhonePage::Tool(pocket.chat(agent), Tool::Review)
}

#[test]
fn a_tapped_agent_is_on_top_at_the_press_and_fills_after() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let mut rows = p.app.screen().agents.iter();
        let row = rows.find(|row| row.row.card.agent == agent).unwrap();
        let open = row.menu.open.clone();
        p.app.press(&open);
        assert_eq!(p.stack(), [PhonePage::Chat(p.chat(&agent))]);
        p.w.settle();
        assert!(p.app.screen().chats.contains_key(&p.chat(&agent)));
    });
}

#[test]
fn back_returns_to_the_page_beneath_as_it_was_left() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        p.open(&agent);
        let chat = p.ids();
        p.open_over(review(&p, &agent));
        p.back();
        assert_eq!(p.ids(), chat, "the same page, not another");
        p.back();
        assert_eq!(p.stack(), []);
        assert!(p.app.screen().pages.fleet.is_some());
        assert_eq!(
            p.frame().back,
            Offer::Hidden,
            "the app is left by the system"
        );
    });
}

#[test]
fn back_pressed_twice_takes_one_page() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        p.open(&agent);
        p.open_over(review(&p, &agent));
        let back = p.frame().back.clone();
        p.press(&back);
        p.press(&back);
        assert_eq!(p.stack(), [PhonePage::Chat(p.chat(&agent))]);
    });
}

#[test]
fn a_page_asked_for_as_the_last_one_slides_away_is_the_one_shown() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        p.open(&agent);
        let swiped = p.frame().back.clone();
        p.open_over(review(&p, &agent));
        p.press(&swiped);
        assert_eq!(p.stack().last(), Some(&review(&p, &agent)));
    });
}

#[test]
fn each_tab_keeps_its_pages_and_the_one_on_show_goes_to_its_foot() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        p.open(&agent);
        p.open_over(review(&p, &agent));
        let pages = p.ids();
        p.go(PhoneIntent::Tab(Tab::Devices));
        assert_eq!((p.frame().tab, p.stack()), (Tab::Devices, vec![]));
        assert!(p.app.screen().pages.devices.is_some());
        p.go(PhoneIntent::Tab(Tab::Agents));
        assert_eq!(p.ids(), pages);
        p.go(PhoneIntent::Tab(Tab::Agents));
        assert_eq!(p.stack(), []);
    });
}

#[test]
fn a_chat_on_another_tabs_stack_keeps_its_place_however_long_they_are_away() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        p.open(&agent);
        p.go(PhoneIntent::Tab(Tab::Devices));
        assert!(p.app.screen().chats.is_empty(), "nothing of it is drawn");
        p.w.advance(60 * 60_000);
        p.go(PhoneIntent::Tab(Tab::Agents));
        assert!(p.app.screen().chats.contains_key(&p.chat(&agent)));
    });
}

#[test]
fn a_phone_with_a_back_of_its_own_goes_from_devices_to_agents_then_leaves() {
    on_each_phone(|mut p| {
        p.go(PhoneIntent::Tab(Tab::Devices));
        let back = p.frame().back.clone();
        match p.config.system_back {
            false => assert_eq!(back, Offer::Hidden),
            true => {
                p.press(&back);
                assert_eq!(p.frame().tab, Tab::Agents);
                assert_eq!(p.frame().back, Offer::Hidden);
            }
        }
    });
}

#[test]
fn a_phone_with_a_back_of_its_own_clears_a_search_of_the_list_first() {
    on_each_phone(|mut p| {
        p.agent("fix-login");
        p.agent("other");
        let search = FieldId::AgentSearch(p.profile());
        p.app.write_over(&search, "fix");
        p.w.settle();
        assert_eq!(p.app.screen().agents.len(), 1);
        let back = p.frame().back.clone();
        match p.config.system_back {
            false => assert_eq!(back, Offer::Hidden),
            true => {
                p.press(&back);
                assert_eq!(p.app.screen().agents.len(), 2);
            }
        }
    });
}

#[test]
fn new_agent_is_a_sheet_on_the_iphone_and_a_page_on_android() {
    on_each_phone(|mut p| {
        p.new_agent();
        assert!(p.on_new_agent());
        match p.is_iphone() {
            true => assert_eq!(p.stack(), []),
            false => assert_eq!(p.sheet(), None),
        }
        p.back();
        assert!(!p.on_new_agent());
    });
}

#[test]
fn back_leaves_the_folder_chooser_before_it_leaves_new_agent() {
    on_each_phone(|mut p| {
        p.new_agent();
        let page = |p: &Pocket| p.app.screen().pages.new_agent.clone().expect("it is open");
        let choose = page(&p).choose_folder;
        p.app.press(&choose);
        p.w.settle();
        assert!(page(&p).folders.is_some());
        p.back();
        assert!(page(&p).folders.is_none() && p.on_new_agent());
        p.back();
        assert!(!p.on_new_agent());
    });
}

#[test]
fn what_is_written_in_new_agent_is_there_when_it_opens_again() {
    on_each_phone(|mut p| {
        p.new_agent();
        p.write_new_agent("fix the login");
        p.back();
        p.new_agent();
        assert_eq!(p.new_agent_written(), "fix the login");
    });
}

#[test]
fn a_started_agent_opens_straight_over_the_list() {
    on_each_phone(|mut p| {
        let other = p.agent("other");
        p.open(&other);
        p.new_agent();
        p.start();
        let started = p.studio.agents().into_iter().find(|agent| *agent != other);
        let started = p.chat(&started.expect("an agent is started"));
        assert_eq!(p.stack(), [PhonePage::Chat(started)]);
        assert!(!p.on_new_agent());
        p.back();
        assert_eq!(p.stack(), []);
    });
}

#[test]
fn settling_the_agent_goes_back_to_what_is_beneath_that_is_not_its() {
    on_each_phone(|mut p| {
        let other = p.agent("other");
        let agent = p.agent("fix-login");
        p.open(&other);
        p.tap_notice(&p.chat(&agent), None);
        p.open_over(review(&p, &agent));
        p.open_over(PhonePage::Message(p.chat(&agent)));
        p.go(Act::Fleet(p.profile(), FleetAct::Settle(agent.clone())));
        assert_eq!(p.stack(), [PhonePage::Chat(p.chat(&other))]);
    });
}

#[test]
fn deleting_the_agent_takes_every_page_of_it_wherever_it_is() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let other = p.agent("other");
        p.open(&agent);
        p.open_over(review(&p, &agent));
        p.tap_notice(&p.chat(&other), None);
        p.go(Act::Fleet(p.profile(), FleetAct::Settle(agent.clone())));
        p.go(Act::Fleet(p.profile(), FleetAct::Delete(agent.clone())));
        let around = p.app.screen().pages.agents.as_ref().unwrap();
        let Some(AgentQuestion::Delete { delete, .. }) = around.question.clone() else {
            panic!("it asks first");
        };
        p.app.press(&delete);
        p.w.settle();
        assert_eq!(p.stack(), [PhonePage::Chat(p.chat(&other))]);
        assert_eq!(p.frame().gone, None, "they know: they did it");
    });
}

#[test]
fn an_agent_deleted_elsewhere_takes_its_pages_and_the_person_is_told() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        p.open(&agent);
        p.open_over(review(&p, &agent));
        p.studio.delete(&agent);
        p.w.settle();
        assert_eq!(p.stack(), []);
        let gone = p.frame().gone.clone().expect("it is said");
        assert_eq!(
            (gone.name.as_deref(), gone.why),
            (Some("fix-login"), Gone::Deleted)
        );
        p.press(&gone.put_away);
        assert_eq!(p.frame().gone, None);
    });
}

#[test]
fn a_picker_or_the_card_over_the_chat_covers_it_and_back_puts_it_away_first() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let model = |value: &str| wire::OfferedModel {
            value: value.to_owned(),
            ..Default::default()
        };
        let offers = wire::Catalogue {
            models: vec![model("opus"), model("sonnet")],
            ..Default::default()
        };
        p.open(&agent);
        p.studio.agent_offers(&agent, &offers);
        let model = serde_json::json!({ "type": "model", "model": "opus" });
        p.studio.says(&agent, model);
        p.w.settle();
        let field = FieldId::Message(p.chat(&agent));
        p.app.type_into(&field, "/model");
        let send = p.app.screen().chats[&p.chat(&agent)].composer.send.clone();
        p.app.press(&send);
        p.w.settle();
        let chat = p.chat(&agent);
        let card = |p: &Pocket| p.app.screen().chats[&chat].parts.card.clone();
        assert_eq!(
            card(&p).and_then(|card| card.picking),
            Some(AgentSetting::Model)
        );
        assert_eq!(p.reading(), None, "the chat is covered");
        p.back();
        assert_eq!(card(&p).and_then(|card| card.picking), None);
        assert_eq!(p.stack(), [PhonePage::Chat(chat.clone())]);
        assert_eq!(p.reading(), Some(chat.clone()));

        p.go(Act::Card(chat.clone(), CardAct::Open));
        assert!(card(&p).is_some_and(|card| card.open));
        assert_eq!(p.reading(), None, "the chat is covered");
        p.back();
        assert!(card(&p).is_some_and(|card| !card.open));
        assert_eq!(p.stack(), [PhonePage::Chat(chat.clone())]);

        p.go(Act::Card(chat.clone(), CardAct::Open));
        p.open_over(PhonePage::Tool(chat.clone(), Tool::Files));
        p.back();
        assert_eq!(p.reading(), Some(chat.clone()), "the chat, not its card");
    });
}

#[test]
fn lines_added_from_a_page_over_the_chat_open_its_message_with_the_keys_once() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let chat = p.chat(&agent);
        p.open(&agent);
        let files = PhonePage::Tool(chat.clone(), Tool::Files);
        p.open_over(files.clone());
        let refer = app_core::message::MessageAct::Refer {
            reference: "src/main.rs:3".to_owned(),
            at: None,
        };
        let write = app_core::composer::ComposerAct::Write(refer);
        p.go(Act::Composer(chat.clone(), write));
        assert_eq!(p.stack().last(), Some(&PhonePage::Message(chat.clone())));
        let keys = p.frame().keys.as_ref().expect("the field takes the keys");
        assert_eq!(keys.field, FieldId::Message(chat.clone()));
        assert_eq!(p.reading(), Some(chat.clone()), "the chat is on screen");
        p.back();
        assert_eq!(p.stack().last(), Some(&files));
        assert_eq!(p.frame().keys, None, "not asked again");
    });
}

#[test]
fn switching_account_takes_every_page_of_the_old_one_and_keeps_settings() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let work = p.phone.add_profile("work");
        p.w.settle();
        p.open(&agent);
        p.go(PhoneIntent::Open(PhonePage::Settings));
        let switch = AccountsAct::Switch(ByteKey(work.profile()));
        p.go(Act::Accounts(switch));
        assert!(
            p.app.screen().pages.settings.is_some(),
            "it shows how it went"
        );
        match p.is_iphone() {
            true => assert_eq!((p.stack(), p.sheet()), (vec![], Some(SheetKind::Settings))),
            false => assert_eq!(p.stack(), [PhonePage::Settings]),
        }
        p.back();
        assert_eq!(p.stack(), []);
        assert!(p.app.screen().chats.is_empty());
    });
}

#[test]
fn going_back_before_the_other_account_has_answered_shows_the_first() {
    on_each_phone(|mut p| {
        p.agent("fix-login");
        let work = p.phone.add_profile("work");
        work.agent("plan-sprint");
        p.w.settle();
        let held = p.w.hold_reply(&p.app, Kind::Inventory, work);
        let switch = |to: &Machine| Act::Accounts(AccountsAct::Switch(ByteKey(to.profile())));
        p.go(switch(&work));
        assert!(p.app.screen().agents.is_empty());
        p.go(switch(&p.phone));
        p.w.release(held);
        p.w.settle();
        let agents = p.app.screen().agents.iter();
        let names: Vec<_> = agents.map(|row| row.row.card.name.as_str()).collect();
        assert_eq!(names, ["fix-login"]);
    });
}

#[test]
fn the_list_of_accounts_is_a_sheet_over_where_they_are() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        p.open(&agent);
        p.go(PhoneIntent::Accounts);
        assert_eq!(p.sheet(), Some(SheetKind::Accounts));
        assert!(p.app.screen().pages.accounts.is_some());
        p.back();
        assert_eq!(
            (p.stack(), p.sheet()),
            (vec![PhonePage::Chat(p.chat(&agent))], None)
        );
    });
}

#[test]
fn an_account_offer_waits_for_new_agent_and_only_its_buttons_answer_it() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        p.open(&agent);
        p.new_agent();
        p.studio.sign_in("ada@example.com");
        p.studio.offers_its_account_to(p.phone);
        p.w.settle();
        let account = p.app.screen().pages.account.as_ref();
        let offer = account.and_then(|account| account.offer.clone());
        let Some(SignInOfferView::Received { decline, .. }) = offer else {
            panic!("the studio's account is offered: {offer:?}");
        };
        assert!(!p.frame().offer);

        p.back();
        assert_eq!(
            (p.stack(), p.sheet()),
            (vec![PhonePage::Chat(p.chat(&agent))], None)
        );
        assert!(p.frame().offer);
        assert_eq!(p.frame().back, Offer::Disabled(()));
        assert_eq!(p.reading(), None);

        p.app.press(&decline);
        p.w.settle();
        assert!(!p.frame().offer);
        assert_eq!(p.reading(), Some(p.chat(&agent)));
    });
}

#[test]
fn a_back_pressed_as_the_page_goes_by_itself_takes_nothing_more() {
    on_each_phone(|mut p| {
        let other = p.agent("other");
        let agent = p.agent("fix-login");
        p.open(&other);
        p.tap_notice(&p.chat(&agent), None);
        let back = p.frame().back.clone();
        p.studio.delete(&agent);
        p.w.settle();
        p.press(&back);
        assert_eq!(p.stack(), [PhonePage::Chat(p.chat(&other))]);
    });
}

#[test]
fn a_failed_delete_leaves_them_in_its_chat_with_what_they_wrote() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let chat = p.chat(&agent);
        p.go(Act::Fleet(p.profile(), FleetAct::Settle(agent.clone())));
        p.tap_notice(&chat, None);
        let field = FieldId::Message(chat.clone());
        p.app.write_over(&field, "half a thought");
        p.go(Act::Fleet(p.profile(), FleetAct::Delete(agent.clone())));
        p.w.cut(p.studio, p.phone);
        let around = p.app.screen().pages.agents.as_ref().unwrap();
        let Some(AgentQuestion::Delete { delete, .. }) = around.question.clone() else {
            panic!("it asks first");
        };
        p.app.press(&delete);
        p.w.advance(60_000);
        assert_eq!(p.stack(), [PhonePage::Chat(chat)]);
        assert_eq!(p.app.written(&field).text, "half a thought");
    });
}

#[test]
fn a_window_built_again_shows_the_same_place() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        p.open(&agent);
        p.open_over(review(&p, &agent));
        p.new_agent();
        p.write_new_agent("fix the login");
        let (pages, sheet) = (p.ids(), p.sheet());
        p.app.remount();
        assert_eq!((p.ids(), p.sheet()), (pages, sheet));
        assert_eq!(p.new_agent_written(), "fix the login");
    });
}

#[test]
fn the_agents_of_a_phone_paired_with_nothing_are_the_devices_it_could_pair_with() {
    on_each_phone(|mut p| {
        assert!(p.app.screen().pages.devices.is_none());
        p.phone.unpair(p.studio);
        p.w.settle();
        assert_eq!(p.frame().tab, Tab::Agents);
        assert!(p.app.screen().pages.devices.is_some());
    });
}

/// Opens Usage, then the account on it.
fn open_account(p: &mut Pocket) {
    p.go(PhoneIntent::Open(PhonePage::Usage));
    let page = p.app.screen().pages.usage.as_ref();
    let open = page.expect("Usage is open").accounts[0].open.clone();
    p.app.press(&open);
    p.w.settle();
    assert_eq!(p.stack(), [PhonePage::Usage, PhonePage::UsageAccount]);
}

fn account_open(p: &Pocket) -> bool {
    let page = p.app.screen().pages.usage.as_ref();
    page.expect("Usage is open").open.is_some()
}

#[test]
fn back_from_an_account_returns_to_every_account() {
    on_each_phone(|mut p| {
        p.studio.signs_in_to("claude", "sam@example.com");
        p.w.settle();
        open_account(&mut p);
        assert!(account_open(&p));
        p.back();
        assert_eq!(p.stack(), [PhonePage::Usage]);
        assert!(!account_open(&p));
    });
}

#[test]
fn usage_opens_on_every_account_however_an_account_was_left() {
    on_each_phone(|mut p| {
        p.studio.signs_in_to("claude", "sam@example.com");
        p.w.settle();
        open_account(&mut p);
        // The foot of the tab takes every page at once.
        p.go(PhoneIntent::Tab(Tab::Agents));
        assert_eq!(p.stack(), []);
        p.go(PhoneIntent::Open(PhonePage::Usage));
        assert!(!account_open(&p));
    });
}

#[test]
fn a_phone_with_a_back_of_its_own_leaves_a_devices_page_for_the_list_first() {
    on_each_phone(|mut p| {
        p.go(PhoneIntent::Tab(Tab::Devices));
        let devices = p.app.screen().pages.devices.as_ref();
        let open = devices.expect("Devices is open").rows[0].open.clone();
        p.app.press(&open);
        p.w.settle();
        let open = |p: &Pocket| {
            let devices = p.app.screen().pages.devices.as_ref();
            devices.expect("Devices is open").open.is_some()
        };
        assert!(open(&p));
        if p.config.system_back {
            p.back();
            assert!(!open(&p));
            assert_eq!(p.frame().tab, Tab::Devices);
            p.back();
            assert_eq!(p.frame().tab, Tab::Agents);
        }
    });
}
