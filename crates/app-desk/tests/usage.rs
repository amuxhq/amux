//! What is left of the person's provider accounts, redeeming a reset of
//! one, and what their agents used.

use app_core::accounts::AccountsAct;
use app_core::kit::{Effect, HostNews, Kind, Ms, Zone};
use app_core::usage::{AccountPage, ActivityPage, Charged, RedeemStanding, Summed, UsagePage};
use app_core::{Act, ActivityRange, LimitStanding, Offer, Page, ResetRedeemed, Why};
use app_desk::{DeskCore, DeskIntent};
use app_test::{START, TestApp};
use app_world::{Machine, SESSION, WEEK, World};
use ui_state::AgentKey;
use wire::ByteKey;

const MINUTE: Ms = 60 * 1000;
const HOUR: Ms = 60 * MINUTE;
const DAY: Ms = 24 * HOUR;
const SAM: &str = "sam@example.invalid";
const WORK: &str = "sam@work.invalid";

/// A person at their laptop, who also has a studio paired with it.
struct Person {
    w: World,
    studio: Machine,
    laptop: Machine,
    app: TestApp<DeskCore>,
}

fn person() -> Person {
    with_sandboxes(false)
}

fn with_sandboxes(on: bool) -> Person {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    laptop.sandboxes(|at| at.on = on);
    let mut app = w.attach::<DeskCore>(laptop);
    let front = AccountsAct::Switch(ByteKey(laptop.profile()));
    app.press_stale(Act::Accounts(front));
    w.settle();
    Person {
        w,
        studio,
        laptop,
        app,
    }
}

/// The studio's Codex is signed in to an account that has used most of its
/// week and has a reset to redeem, and the person is on its page.
fn with_a_reset() -> Person {
    let mut p = person();
    p.w.at_provider("codex", SAM, |account| {
        account.uses(WEEK, 80.0, START + 3 * DAY);
        account.gives_reset("first");
        account.gives_reset("second");
    });
    p.studio.signs_in_to("codex", SAM);
    p.open();
    p.open_account(SAM);
    p
}

impl Person {
    fn open(&mut self) {
        self.app.press_stale(DeskIntent::OpenPage(Page::Usage));
        self.w.settle();
    }

    fn close(&mut self) {
        self.app.press_stale(DeskIntent::OpenPage(Page::Fleet));
        self.w.settle();
    }

    fn page(&self) -> &UsagePage {
        self.app.screen().pages.usage.as_ref().expect("it is open")
    }

    fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    fn open_account(&mut self, email: &str) {
        let accounts = self.page().accounts.iter();
        let mut of = accounts.filter(|line| line.account.email == email);
        let open = of.next().expect("it is listed").open.clone();
        self.press(&open);
    }

    fn account(&self) -> &AccountPage {
        self.page().open.as_ref().expect("an account is open")
    }

    /// What is left of each window of the account called this, in percent.
    fn left(&self, email: &str) -> Vec<u8> {
        let accounts = self.page().accounts.iter();
        let mut of = accounts.filter(|line| line.account.email == email);
        let limits = &of.next().expect("it is listed").account.limits;
        limits.iter().map(|limit| limit.left_percent).collect()
    }

    /// Asks to redeem the first reset, and says yes, with nothing else
    /// having happened yet.
    fn redeem(&mut self) {
        let redeem = self.account().resets[0].redeem.clone();
        self.press(&redeem);
        let yes = self.page().question.as_ref().expect("it asks").yes.clone();
        self.app.press(&yes);
    }

    /// How many resets the account still has at its provider.
    fn resets_left(&mut self) -> usize {
        let mut left = 0;
        self.w
            .at_provider("codex", SAM, |account| left = account.resets.len());
        left
    }

    fn activity(&self) -> &ActivityPage {
        self.page().shown_activity().expect("it was answered")
    }

    fn pick(&mut self, range: ActivityRange) {
        let ranges = self.page().ranges.iter();
        let mut line = ranges.filter(|line| line.range == range);
        let pick = line.next().expect("it is offered").pick.clone();
        self.press(&pick);
    }

    /// An agent on `at` that has used this many tokens and is done.
    fn agent_that_used(&mut self, at: Machine, name: &str, tokens: u64) -> AgentKey {
        let agent = at.agent(name);
        at.agent_uses(&agent, "claude-opus-5-5", tokens);
        at.agent_says(&agent, "done");
        self.w.settle();
        agent
    }
}

// --- limits -----------------------------------------------------------

#[test]
fn one_account_on_two_devices_is_listed_once_with_the_newest_word() {
    let mut p = person();
    p.w.at_provider("codex", SAM, |account| {
        account.uses(WEEK, 10.0, START + 3 * DAY);
    });
    p.studio.signs_in_to("codex", SAM);
    p.w.advance(HOUR);
    p.w.at_provider("codex", SAM, |account| {
        account.uses(WEEK, 40.0, START + 3 * DAY);
    });
    p.laptop.signs_in_to("codex", SAM);
    p.open();
    assert_eq!(p.page().accounts.len(), 1);
    assert_eq!(p.left(SAM), [100, 60]);
}

#[test]
fn opening_usage_has_every_device_read_its_limits_again() {
    let mut p = person();
    p.studio.signs_in_to("codex", SAM);
    p.laptop.signs_in_to("claude", WORK);
    p.w.advance(HOUR);
    for (provider, email) in [("codex", SAM), ("claude", WORK)] {
        p.w.at_provider(provider, email, |account| {
            account.uses(SESSION, 30.0, START + 5 * HOUR);
        });
    }
    let held = p.w.hold_request(&p.app, Kind::RefreshLimits, p.studio);
    p.open();
    assert_eq!(p.left(SAM), [100, 100], "what was known shows meanwhile");
    p.w.release(held);
    p.w.settle();
    assert_eq!(p.left(SAM), [70, 100]);
    assert_eq!(p.left(WORK), [70, 100]);
}

#[test]
fn nobody_is_asked_for_limits_until_usage_is_open() {
    let mut p = person();
    p.studio.signs_in_to("codex", SAM);
    p.w.at_provider("codex", SAM, |account| {
        account.uses(SESSION, 30.0, START + 5 * HOUR);
    });
    p.w.advance(HOUR);
    let story = p.w.story().join("\n");
    assert!(!story.contains("RefreshLimits"), "{story}");
    assert!(!story.contains("GetActivity"), "{story}");
}

#[test]
fn a_device_back_in_reach_reads_its_limits_for_the_open_page() {
    let mut p = person();
    p.studio.signs_in_to("codex", SAM);
    p.w.settle();
    p.w.cut(p.studio, p.laptop);
    p.open();
    p.w.at_provider("codex", SAM, |account| {
        account.uses(WEEK, 50.0, START + 3 * DAY);
    });
    assert_eq!(p.left(SAM), [100, 100]);
    p.w.mend(p.studio, p.laptop);
    p.w.advance(60_000);
    assert_eq!(p.left(SAM), [100, 50]);
}

#[test]
fn an_account_on_a_device_out_of_reach_keeps_its_last_reading_and_its_time() {
    let mut p = person();
    p.w.at_provider("codex", SAM, |account| {
        account.uses(WEEK, 50.0, START + 3 * DAY);
    });
    p.studio.signs_in_to("codex", SAM);
    p.w.settle();
    p.w.cut(p.studio, p.laptop);
    p.w.advance(HOUR);
    p.open();
    assert_eq!(p.left(SAM), [100, 50]);
    assert_eq!(p.page().accounts[0].account.read_at_ms, Some(START));
}

#[test]
fn a_window_that_resets_is_full_again_with_nothing_pressed() {
    let mut p = person();
    p.w.at_provider("codex", SAM, |account| {
        account.uses(SESSION, 90.0, START + HOUR);
    });
    p.laptop.signs_in_to("codex", SAM);
    p.open();
    assert_eq!(p.left(SAM), [10, 100]);
    p.w.advance(HOUR + 60_000);
    assert_eq!(p.left(SAM), [100, 100]);
}

#[test]
fn a_limit_the_provider_stops_at_reads_as_spent() {
    let mut p = person();
    p.w.at_provider("codex", SAM, |account| {
        account.uses(SESSION, 97.0, START + HOUR);
        account.windows[0].blocked = true;
    });
    p.laptop.signs_in_to("codex", SAM);
    p.open();
    let limit = &p.page().accounts[0].account.limits[0];
    assert_eq!(limit.left_percent, 0);
    assert_eq!(limit.standing, LimitStanding::Blocked);
    assert_eq!(limit.resets_at_ms, Some(START + HOUR));
}

#[test]
fn an_account_with_no_limits_has_none_and_is_not_a_failure() {
    let mut p = person();
    p.w.at_provider("claude", WORK, |account| account.windows.clear());
    p.laptop.signs_in_to("claude", WORK);
    p.open();
    assert!(!p.page().loading);
    let account = &p.page().accounts[0].account;
    assert!(account.signed_in && account.limits.is_empty());
    assert_eq!(p.page().nearest, None);
}

#[test]
fn what_is_left_shows_beside_the_chats_without_opening_usage() {
    let mut p = person();
    p.w.at_provider("codex", SAM, |account| {
        account.uses(WEEK, 80.0, START + 3 * DAY);
    });
    p.studio.signs_in_to("codex", SAM);
    p.laptop.signs_in_to("claude", WORK);
    p.w.settle();
    let left = p.app.screen().frame.usage.clone().expect("it is known");
    assert_eq!(left.nearest().expect("one has limits").email, SAM);
}

#[test]
fn an_account_beside_the_chats_opens_usage_at_its_own_page() {
    let mut p = person();
    p.studio.signs_in_to("codex", SAM);
    p.laptop.signs_in_to("claude", WORK);
    p.w.settle();
    let left = p.app.screen().frame.usage.clone().expect("it is known");
    let work = left.accounts.iter().find(|account| account.email == WORK);
    let key = work.expect("it is listed").key.clone();
    let at = p
        .app
        .screen()
        .frame
        .usage_at
        .iter()
        .find(|at| at.account == key);
    let open = at.expect("it opens").open.clone();
    p.app.press(&open);
    p.w.settle();
    assert_eq!(p.app.screen().frame.rail, app_desk::Rail::Usage);
    assert_eq!(p.account().account.email, WORK);
}

#[test]
fn an_account_signed_out_of_keeps_what_it_used_and_is_never_the_nearest() {
    let mut p = person();
    p.w.at_provider("claude", SAM, |account| {
        account.uses(WEEK, 99.0, START + 3 * DAY);
    });
    p.laptop.signs_in_to("claude", SAM);
    p.agent_that_used(p.laptop, "fix-login", 1_000);
    p.laptop.signs_in_to("claude", WORK);
    p.open();
    let emails: Vec<&str> = (p.page().accounts.iter())
        .map(|line| line.account.email.as_str())
        .collect();
    assert_eq!(emails, [WORK, SAM]);
    let gone = &p.page().accounts[1].account;
    assert!(!gone.signed_in);
    assert_eq!(gone.tokens_7d, 1_000);
    assert_eq!(p.page().nearest, Some(0));
}

#[test]
fn an_open_account_stays_open_wherever_it_moves_in_the_list() {
    let mut p = person();
    p.laptop.signs_in_to("codex", WORK);
    p.open();
    p.open_account(WORK);
    p.studio.signs_in_to("claude", SAM);
    p.w.settle();
    assert_eq!(p.page().accounts[1].account.email, WORK);
    assert_eq!(p.account().account.email, WORK);
}

// --- redeeming ----------------------------------------------------------

#[test]
fn a_reset_is_redeemed_only_once_the_person_says_yes() {
    let mut p = with_a_reset();
    let redeem = p.account().resets[0].redeem.clone();
    p.press(&redeem);
    let question = p.page().question.as_ref().expect("it asks");
    let left: Vec<u8> = (question.account.limits.iter())
        .map(|limit| limit.left_percent)
        .collect();
    assert_eq!(left, [100, 20], "what is left now is said");
    let no = question.no.clone();
    p.press(&no);
    assert_eq!(p.page().question, None);
    assert_eq!(p.resets_left(), 2);

    p.redeem();
    p.w.settle();
    assert_eq!(p.resets_left(), 1);
    assert_eq!(
        p.account().redeem,
        Some(RedeemStanding::Came(ResetRedeemed::Reset))
    );
    assert_eq!(p.left(SAM), [100, 100]);
}

#[test]
fn a_yes_that_comes_after_the_question_has_gone_redeems_nothing() {
    let mut p = with_a_reset();
    let redeem = p.account().resets[0].redeem.clone();
    p.press(&redeem);
    let yes = p.page().question.as_ref().expect("it asks").yes.clone();
    p.press(&p.account().close.clone());
    let Offer::Ready(yes) = yes else {
        panic!("it can be redeemed");
    };
    p.app.press_stale(yes);
    p.w.settle();
    assert_eq!(p.resets_left(), 2);
}

#[test]
fn the_reset_asked_about_is_the_one_redeemed_whatever_moves_behind() {
    let mut p = with_a_reset();
    let redeem = p.account().resets[1].redeem.clone();
    p.press(&redeem);
    p.w.at_provider("codex", SAM, |account| {
        account.resets.remove(0);
        account.gives_reset("third");
    });
    p.w.advance(HOUR);
    p.close();
    p.open();
    p.open_account(SAM);
    let resets = p.account().resets.iter();
    let ids: Vec<&str> = resets.map(|line| line.reset.id.as_str()).collect();
    assert_eq!(ids, ["second", "third"]);
    p.redeem();
    p.w.settle();
    let mut left = Vec::new();
    p.w.at_provider("codex", SAM, |account| {
        left = account
            .resets
            .iter()
            .map(|reset| reset.id.clone())
            .collect();
    });
    assert_eq!(left, ["third"]);
}

#[test]
fn a_reset_no_device_in_reach_can_redeem_says_so() {
    let mut p = with_a_reset();
    p.w.cut(p.studio, p.laptop);
    p.w.advance(60_000);
    let redeem = &p.account().resets[0].redeem;
    assert_eq!(*redeem, Offer::Disabled(Why::NoDeviceSignedIn));
}

#[test]
fn a_device_signed_in_elsewhere_since_refuses_and_says_why() {
    let mut p = with_a_reset();
    let held = p.w.hold_request(&p.app, Kind::RedeemReset, p.studio);
    p.redeem();
    p.w.until_held(&held);
    p.studio.signs_in_to("codex", WORK);
    p.w.release(held);
    p.w.settle();
    assert_eq!(p.resets_left(), 2);
    let came = &p.account().redeem;
    assert!(matches!(came, Some(RedeemStanding::Failed(_))), "{came:?}");
}

#[test]
fn a_redeem_whose_answer_is_lost_spends_one_reset() {
    let mut p = with_a_reset();
    let held = p.w.hold_reply(&p.app, Kind::RedeemReset, p.studio);
    p.redeem();
    p.w.until_held(&held);
    p.w.lose(held);
    p.w.settle();
    assert_eq!(p.resets_left(), 1);
    assert_eq!(
        p.account().redeem,
        Some(RedeemStanding::Came(ResetRedeemed::Reset))
    );
}

#[test]
fn a_redeem_lost_twice_may_have_happened_and_no_more_go_until_the_resets_are_read() {
    let mut p = with_a_reset();
    let first = p.w.hold_reply(&p.app, Kind::RedeemReset, p.studio);
    p.redeem();
    p.w.until_held(&first);
    let second = p.w.hold_reply(&p.app, Kind::RedeemReset, p.studio);
    p.w.lose(first);
    p.w.until_held(&second);
    let unread = p.w.hold_request(&p.app, Kind::RefreshLimits, p.studio);
    p.w.lose(second);
    p.w.settle();
    assert_eq!(p.account().redeem, Some(RedeemStanding::MayHave));
    assert_eq!(p.account().resets[0].redeem, Offer::Disabled(Why::Working));
    p.w.advance(1_000);
    p.w.release(unread);
    p.w.settle();
    assert_eq!(p.resets_left(), 1);
    assert_eq!(p.account().resets.len(), 1);
    assert!(matches!(p.account().resets[0].redeem, Offer::Ready(_)));
}

#[test]
fn one_reset_is_redeemed_at_a_time_and_closing_usage_does_not_forget_it() {
    let mut p = with_a_reset();
    let held = p.w.hold_request(&p.app, Kind::RedeemReset, p.studio);
    p.redeem();
    p.w.until_held(&held);
    p.close();
    p.open();
    p.open_account(SAM);
    assert_eq!(p.account().redeem, Some(RedeemStanding::UnderWay));
    let another = &p.account().resets[1].redeem;
    assert_eq!(*another, Offer::Disabled(Why::Working));
    p.w.release(held);
    p.w.settle();
    assert_eq!(p.resets_left(), 1);
}

#[test]
fn what_came_of_a_redeem_is_said_on_its_own_account_until_it_is_seen() {
    let mut p = with_a_reset();
    p.laptop.signs_in_to("claude", WORK);
    let held = p.w.hold_request(&p.app, Kind::RedeemReset, p.studio);
    p.redeem();
    p.w.until_held(&held);
    p.open_account(WORK);
    p.w.release(held);
    p.w.settle();
    assert_eq!(p.account().redeem, None);
    p.close();
    p.open();
    p.open_account(SAM);
    assert_eq!(
        p.account().redeem,
        Some(RedeemStanding::Came(ResetRedeemed::Reset))
    );
    p.open_account(WORK);
    p.open_account(SAM);
    assert_eq!(p.account().redeem, None, "it was seen");
}

#[test]
fn a_reset_another_device_redeemed_first_is_said_to_be_gone() {
    let mut p = with_a_reset();
    p.w.at_provider("codex", SAM, |account| {
        account.resets.remove(0);
    });
    p.redeem();
    p.w.settle();
    assert_eq!(
        p.account().redeem,
        Some(RedeemStanding::Came(ResetRedeemed::NoCredit))
    );
    assert_eq!(p.resets_left(), 1);
}

#[test]
fn a_redeem_with_nothing_to_reset_keeps_the_reset() {
    let mut p = with_a_reset();
    p.w.at_provider("codex", SAM, |account| {
        account.uses(WEEK, 0.0, START + 3 * DAY);
    });
    p.redeem();
    p.w.settle();
    assert_eq!(
        p.account().redeem,
        Some(RedeemStanding::Came(ResetRedeemed::NothingToReset))
    );
    assert_eq!(p.resets_left(), 2);
}

// --- what agents used ---------------------------------------------------

#[test]
fn what_agents_used_is_added_up_over_every_device() {
    let mut p = person();
    p.agent_that_used(p.studio, "fix-login", 3_000);
    p.agent_that_used(p.laptop, "write-docs", 1_000);
    p.open();
    let page = p.activity();
    assert_eq!(page.used.tokens, 4_000);
    assert_eq!((page.devices, page.missing.len()), (2, 0));
    let agents: Vec<(&str, Option<&str>)> = (page.agents.iter())
        .map(|line| (line.used.name.as_str(), line.used.device.as_deref()))
        .collect();
    assert_eq!(
        agents,
        [("fix-login", Some("studio")), ("write-docs", None)]
    );
}

#[test]
fn today_starts_at_the_persons_own_midnight() {
    let mut p = person();
    p.app.host(HostNews::Zone(Zone::named("Pacific/Auckland")));
    p.open();
    p.pick(ActivityRange::Today);
    // It is 11:13:20 in the morning there.
    let midnight = START - (11 * HOUR + 13 * 60_000 + 20_000);
    assert_eq!(p.activity().bars[0].starts_at_ms, midnight);
}

#[test]
fn a_device_that_does_not_answer_in_five_seconds_is_named_and_the_rest_shown() {
    let mut p = person();
    p.agent_that_used(p.studio, "fix-login", 3_000);
    p.agent_that_used(p.laptop, "write-docs", 1_000);
    let _held = p.w.hold_request(&p.app, Kind::GetActivity, p.studio);
    p.open();
    assert_eq!(p.page().activity, None);
    p.w.advance(5_000);
    assert_eq!(p.activity().used.tokens, 1_000);
    assert_eq!(p.activity().missing, ["studio"]);
}

#[test]
fn nothing_used_is_said_only_when_a_device_answered() {
    let mut p = person();
    p.open();
    assert_eq!(p.activity().summed, Summed::Nothing);
    p.close();
    p.w.cut(p.studio, p.laptop);
    let _held = p.w.hold_request(&p.app, Kind::GetActivity, p.laptop);
    p.open();
    p.w.advance(5_000);
    assert_eq!(p.activity().summed, Summed::Unanswered);
}

#[test]
fn only_the_range_picked_shows_whatever_comes_back_late() {
    let mut p = person();
    p.agent_that_used(p.laptop, "write-docs", 1_000);
    p.open();
    let late = p.w.hold_reply(&p.app, Kind::GetActivity, p.laptop);
    p.pick(ActivityRange::Today);
    p.pick(ActivityRange::Month);
    assert_eq!(p.activity().range, ActivityRange::Month);
    p.w.release(late);
    p.w.settle();
    assert_eq!(p.activity().range, ActivityRange::Month);
    assert_eq!(p.activity().bars.len(), 30);
}

#[test]
fn a_range_answered_before_shows_while_it_is_asked_again() {
    let mut p = person();
    p.agent_that_used(p.laptop, "write-docs", 1_000);
    p.open();
    p.close();
    p.agent_that_used(p.laptop, "fix-login", 2_000);
    let held = p.w.hold_reply(&p.app, Kind::GetActivity, p.laptop);
    p.open();
    assert_eq!(p.activity().used.tokens, 1_000);
    p.w.release(held);
    p.w.settle();
    assert_eq!(p.activity().used.tokens, 3_000);
}

#[test]
fn an_open_page_follows_what_agents_use() {
    let mut p = person();
    let agent = p.agent_that_used(p.studio, "fix-login", 1_000);
    p.open();
    p.studio.agent_uses(&agent, "claude-opus-5-5", 500);
    p.studio.agent_says(&agent, "and done");
    p.w.advance(2 * 60_000);
    assert_eq!(p.activity().used.tokens, 1_500);
}

#[test]
fn what_one_profile_used_never_shows_under_another() {
    let mut p = person();
    p.agent_that_used(p.laptop, "write-docs", 1_000);
    p.open();
    assert_eq!(p.activity().used.tokens, 1_000);
    let work = p.laptop.add_profile("work");
    let other = AccountsAct::Switch(ByteKey(work.profile()));
    p.app.press_stale(Act::Accounts(other));
    assert_eq!(p.page().activity, None);
    assert!(p.page().loading && p.page().accounts.is_empty());
    p.w.settle();
    assert_eq!(p.activity().summed, Summed::Nothing);
}

#[test]
fn an_agent_in_the_list_opens_its_chat_and_a_deleted_one_leads_nowhere() {
    let mut p = person();
    let kept = p.agent_that_used(p.studio, "fix-login", 2_000);
    let deleted = p.agent_that_used(p.laptop, "write-docs", 1_000);
    p.laptop.delete(&deleted);
    p.w.settle();
    p.open();
    let agents = &p.activity().agents;
    assert!(agents[1].used.deleted && agents[1].open == Offer::Hidden);
    let open = agents[0].open.clone();
    p.press(&open);
    assert_eq!(p.app.screen().frame.chat, Some(p.laptop.chat(&kept)));
}

#[test]
fn a_model_with_no_price_is_said_to_be_left_out_of_the_cost() {
    let mut p = person();
    let agent = p.laptop.agent("fix-login");
    p.laptop.agent_uses(&agent, "a-model-nobody-prices", 1_000);
    p.laptop.agent_says(&agent, "done");
    p.w.settle();
    p.open();
    let used = p.activity().used;
    assert!(used.unpriced);
    assert_eq!((used.tokens, used.cost_micros), (1_000, None));
}

#[test]
fn an_open_account_shows_what_was_used_on_it_alone() {
    let mut p = person();
    p.laptop.signs_in_to("claude", WORK);
    p.studio.signs_in_to("claude", SAM);
    p.agent_that_used(p.laptop, "write-docs", 1_000);
    p.agent_that_used(p.studio, "fix-login", 3_000);
    p.open();
    assert_eq!(p.activity().used.tokens, 4_000);
    p.open_account(WORK);
    assert_eq!(p.activity().used.tokens, 1_000);
    let all = p.page().activity.as_ref().expect("it was answered");
    assert_eq!(all.used.tokens, 4_000, "the page beneath still shows all");
}

#[test]
fn a_list_shown_whole_is_short_again_on_another_account() {
    let mut p = person();
    p.laptop.signs_in_to("claude", WORK);
    p.open();
    let whole = |p: &Person| p.page().lists.iter().filter(|line| line.whole).count();
    let show = p.page().lists[0].show_all.clone();
    p.press(&show);
    assert_eq!(whole(&p), 1);
    p.open_account(WORK);
    assert_eq!(whole(&p), 0);
}

#[test]
fn a_sandbox_both_devices_heard_counts_once_and_is_no_device() {
    let mut p = person();
    p.agent_that_used(p.studio, "fix-login", 3_000);
    let sandbox = [7; 16];
    p.studio.sandbox_used(&sandbox, "fix-totals", "shop", 500);
    p.laptop.sandbox_used(&sandbox, "fix-totals", "shop", 800);
    p.open();
    let page = p.activity();
    assert_eq!(page.used.tokens, 3_800);
    assert_eq!((page.devices, page.sandboxes), (2, true));
}

// --- what companies charge ----------------------------------------------

#[test]
fn companies_are_asked_what_they_charge_only_while_usage_is_open() {
    let mut p = with_sandboxes(true);
    let (here, server) = (p.laptop.host_id(), p.studio.host_id());
    p.laptop.sandboxes(|at| at.charged(here, server, START));
    p.w.settle();
    let laptop = p.laptop;
    let asked = || {
        let mut asked = 0;
        laptop.sandboxes(|at| asked = at.asked.len());
        asked
    };
    p.w.advance(10 * MINUTE);
    assert_eq!(asked(), 0);
    p.open();
    assert_eq!(asked(), 1);
    p.w.advance(6 * MINUTE + MINUTE / 2);
    assert_eq!(asked(), 3);
    p.close();
    p.w.advance(HOUR);
    assert_eq!(asked(), 3);

    // What was said has grown old by now, and says nothing any more.
    p.open();
    let said = p.page().sandboxes.as_ref().expect("three charge");
    assert_eq!(said.companies.len(), 3);
    assert!(
        said.companies
            .iter()
            .all(|it| it.figures == Charged::Nothing)
    );
    let now = p.app.now();
    let (here, server) = (p.laptop.host_id(), p.studio.host_id());
    p.laptop.sandboxes(|at| at.charged(here, server, now));
    p.w.settle();
    let said = p.page().sandboxes.as_ref().expect("three charge");
    assert_eq!(
        said.note,
        "What the companies charge you for amux’s sandboxes. Yours run free on this Mac and \
         studio."
    );
    let fly = &said.companies[0];
    assert_eq!(
        (&*fly.name, &*fly.about),
        ("Fly Sprites", "About, before credits")
    );
    let (Charged::Spent { week, .. }, open) = (&fly.figures, fly.open.clone()) else {
        panic!("Fly is paid by use");
    };
    assert_eq!(week.as_deref(), Some("$4.10"));
    p.press(&open);
    let page = Effect::OpenUrl("https://acme.invalid/billing".to_owned());
    assert!(p.app.effects().contains(&page));
}
