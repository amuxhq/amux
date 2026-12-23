//! The profiles on a device, and the accounts they are signed in to.

use app_core::accounts::{
    AccountChange, AccountNews, AccountView, AccountsAct, AccountsView, DeletionFailure,
    DeletionWent, Holder, LeavingQuestion, ProfileLine, Seller, SignInEnd, SignInWent, Standing,
};
use app_core::kit::{Effect, HostNews, Kind, ProfileId};
use app_core::{Act, FieldId, NotTaken, Offer, Page, Why};
use app_desk::{DeskConfig, DeskCore, DeskIntent};
use app_test::TestApp;
use app_world::{Machine, World};
use wire::ByteKey;

const ADA: &str = "ada@example.com";
const BOB: &str = "bob@example.com";

/// Somebody with the list of their accounts in front of them.
struct Person {
    w: World,
    here: Machine,
    app: TestApp<DeskCore>,
}

/// At a computer, where one agent has been at work.
fn at_a_computer() -> Person {
    let mut w = World::new(1);
    let here = w.machine("laptop");
    here.agent("fix-login");
    Person::start(w, here, Holder::Daemon)
}

/// With a phone, which keeps a profile for each account.
fn with_a_phone() -> Person {
    let mut w = World::new(1);
    let here = w.phone("pixel");
    Person::start(w, here, Holder::App)
}

/// With a phone signed in to two accounts, Ada's in front.
fn with_two_accounts() -> Person {
    let mut p = with_a_phone();
    p.adds(ADA);
    p.adds(BOB);
    p.puts_in_front(ADA);
    p.app.effects();
    p
}

impl Person {
    fn start(mut w: World, here: Machine, holder: Holder) -> Self {
        let config = DeskConfig {
            holder,
            ..DeskConfig::default()
        };
        let app = w.attach_with::<DeskCore>(here, config);
        let mut p = Person { w, here, app };
        p.go(DeskIntent::OpenPage(Page::Accounts));
        p
    }

    fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    fn act(&mut self, act: AccountsAct) {
        self.go(Act::Accounts(act));
    }

    fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    fn hears(&mut self, news: AccountNews) {
        self.app.host(HostNews::Account(news));
        self.w.settle();
    }

    /// Quits the app and opens it again.
    fn quit(mut self) -> Self {
        self.app = self.w.relaunch(self.app);
        self.go(DeskIntent::OpenPage(Page::Accounts));
        self
    }

    // --- what is on screen ------------------------------------------------

    fn page(&self) -> &AccountsView {
        let page = self.app.screen().pages.accounts.as_ref();
        page.expect("the accounts are on screen")
    }

    fn around(&self) -> &AccountView {
        let around = self.app.screen().pages.account.as_ref();
        around.expect("there is a profile")
    }

    fn line(&self, profile: &ProfileId) -> &ProfileLine {
        let mut lines = self.page().accounts.iter();
        let line = lines.find(|line| line.profile.0 == *profile);
        line.expect("the profile is listed")
    }

    /// The line of the account with this email.
    fn account(&self, email: &str) -> &ProfileLine {
        let mut lines = self.page().accounts.iter();
        let line = lines.find(|line| line.email == email);
        line.expect("the account is listed")
    }

    fn emails(&self) -> Vec<&str> {
        let lines = self.page().accounts.iter();
        lines.map(|line| line.email.as_str()).collect()
    }

    fn in_front(&self) -> &ProfileLine {
        &self.around().account
    }

    fn standing(&self) -> Standing {
        self.in_front().standing
    }

    fn question(&self) -> &LeavingQuestion {
        self.page().question.as_ref().expect("something is asked")
    }

    /// Why the last sign-in failed.
    fn sign_in_failed(&self) -> Option<&NotTaken> {
        match self.around().end.as_ref()? {
            SignInEnd::Failed { why, .. } => Some(why),
            SignInEnd::SomebodyElse { .. } => None,
        }
    }

    // --- what they do -----------------------------------------------------

    fn puts_in_front(&mut self, email: &str) {
        let switch = self.account(email).switch.clone();
        self.press(&switch);
    }

    /// Presses Sign In on the profile in front.
    fn signs_in(&mut self) {
        let sign_in = self.in_front().sign_in.clone();
        self.press(&sign_in);
    }

    fn signs_in_as(&mut self, email: &str) {
        self.signs_in();
        self.w.approve_sign_in(email);
    }

    /// An account of the service's as a phone's browser comes back with it.
    fn browser_returns(&mut self, email: &str) {
        let account = self.w.sign_in_a_browser(email);
        self.hears(AccountNews::SignIn(SignInWent::SignedIn(account)));
    }

    /// Adds an account on a phone.
    fn adds(&mut self, email: &str) {
        let add = self.page().add.clone();
        self.press(&add);
        self.browser_returns(email);
        assert_eq!(self.in_front().email, email);
    }

    /// Asks to delete the account, and types this to confirm it.
    fn asks_to_delete(&mut self, email: &str, typed: &str) {
        let delete = self.account(email).delete.clone();
        self.press(&delete);
        self.app.type_into(&FieldId::AccountEmail, typed);
    }

    /// The button that deletes, and what was said of the last try.
    fn deletion(&self) -> (Offer, Option<DeletionFailure>) {
        match self.question() {
            LeavingQuestion::Delete { delete, failed, .. } => (delete.clone(), failed.clone()),
            other => panic!("{other:?}"),
        }
    }

    fn confirms_deletion(&mut self) {
        let (delete, _) = self.deletion();
        self.press(&delete);
    }
}

fn opened(effects: Vec<Effect>) -> Vec<String> {
    let opened = effects.into_iter().filter_map(|effect| match effect {
        Effect::OpenUrl(url) => Some(url),
        _ => None,
    });
    opened.collect()
}

// --- which is in front ----------------------------------------------------------

#[test]
fn an_app_opens_on_the_profile_that_was_in_front_last() {
    let mut p = at_a_computer();
    let work = p.here.add_profile("work");
    p.w.settle();
    assert_eq!(p.in_front().profile.0, p.here.profile());
    let switch = p.line(&work.profile()).switch.clone();
    p.press(&switch);
    let p = p.quit();
    assert_eq!(p.in_front().profile.0, work.profile());
}

#[test]
fn nothing_of_the_profile_left_behind_stays_on_screen() {
    let mut p = at_a_computer();
    let work = p.here.add_profile("work");
    let (first, agent) = (p.here.profile(), p.here.agent("write-docs"));
    p.w.settle();
    p.go(DeskIntent::OpenChat(p.here.chat(&agent)));
    p.go(DeskIntent::OpenPage(Page::NewAgent));
    let field = FieldId::NewAgent(ByteKey(first.clone()));
    p.app.type_into(&field, "look into the crash");
    p.act(AccountsAct::Switch(ByteKey(work.profile())));
    let screen = p.app.screen();
    assert_eq!(screen.frame.chat, None);
    let page = screen.pages.new_agent.as_ref();
    assert!(page.is_none_or(|page| page.profile.0 == work.profile()));
    assert!(screen.chats.keys().all(|chat| chat.profile != first));

    p.act(AccountsAct::Switch(ByteKey(first)));
    p.go(DeskIntent::OpenPage(Page::NewAgent));
    assert_eq!(p.app.written(&field).text, "look into the crash");
}

#[test]
fn going_back_before_the_other_profile_has_answered_shows_the_first() {
    let mut p = at_a_computer();
    let work = p.here.add_profile("work");
    work.agent("plan-sprint");
    p.go(DeskIntent::OpenPage(Page::Fleet));
    let held = p.w.hold_reply(&p.app, Kind::Inventory, work);
    p.act(AccountsAct::Switch(ByteKey(work.profile())));
    assert!(p.app.screen().agents.is_empty());
    p.act(AccountsAct::Switch(ByteKey(p.here.profile())));
    p.w.release(held);
    p.w.settle();
    let agents = p.app.screen().agents.iter();
    let names: Vec<_> = agents.map(|row| row.row.card.name.as_str()).collect();
    assert_eq!(names, ["fix-login"]);
}

#[test]
fn opening_a_chat_of_another_profile_puts_that_profile_in_front() {
    let mut p = at_a_computer();
    let work = p.here.add_profile("work");
    let agent = work.agent("plan-sprint");
    p.go(DeskIntent::OpenChat(work.chat(&agent)));
    assert_eq!(p.in_front().profile.0, work.profile());
    assert!(p.app.screen().chats.contains_key(&work.chat(&agent)));
}

#[test]
fn an_account_not_in_front_says_what_it_last_listed() {
    let mut p = at_a_computer();
    let work = p.here.add_profile("work");
    let studio = p.w.machine("studio");
    p.w.pair(p.here, studio);
    let agent = studio.agent("write-docs");
    studio.say(&agent, "go on");
    studio.agent_does(&agent, &[crate::support::asks_first()]);
    p.w.settle();
    assert_eq!(p.line(&work.profile()).seen, None, "it was never in front");
    p.act(AccountsAct::Switch(ByteKey(work.profile())));
    let p = p.quit();
    let seen = p.line(&p.here.profile()).seen.expect("it was in front");
    assert_eq!((seen.devices, seen.need_you), (1, 1));
}

#[test]
fn a_profile_removed_elsewhere_gives_way_to_another() {
    let mut p = at_a_computer();
    let work = p.here.add_profile("work");
    p.act(AccountsAct::Switch(ByteKey(work.profile())));
    p.app.effects();
    let profile: ProfileId = work.profile();
    work.remove_profile();
    p.w.settle();
    assert!(p.app.effects().contains(&Effect::KeepPreviewData {
        profile,
        workspaces: Vec::new(),
    }));
    assert_eq!(p.in_front().profile.0, p.here.profile());
    assert_eq!(p.page().accounts.len(), 1);
}

// --- signing a computer in ---------------------------------------------------------

#[test]
fn signing_in_opens_the_page_and_shows_the_code_until_it_is_approved() {
    let mut p = at_a_computer();
    assert_eq!(p.standing(), Standing::NoAccount);
    p.signs_in();
    let signing_in = p.around().signing_in.clone().expect("it is under way");
    let code = signing_in.code.expect("the service gave one");
    assert!(!code.code.is_empty());
    assert_eq!(opened(p.app.effects()), [code.page]);
    p.w.approve_sign_in(ADA);
    assert_eq!(p.around().signing_in, None);
    assert_eq!(p.in_front().email, ADA);
    assert_eq!(p.standing(), Standing::Free);
}

#[test]
fn what_a_profile_holds_goes_to_the_account_it_signs_in_to_with_no_question() {
    let mut p = at_a_computer();
    p.signs_in_as(ADA);
    assert_eq!(p.here.signed_in_as().as_deref(), Some(ADA));
    assert_eq!(p.here.agents().len(), 1);
    assert_eq!(p.page().accounts.len(), 1);
}

#[test]
fn a_second_press_of_sign_in_starts_nothing() {
    let mut p = at_a_computer();
    let sign_in = p.in_front().sign_in.clone();
    p.press(&sign_in);
    assert_eq!(p.in_front().sign_in, Offer::Disabled(Why::Working));
    let Offer::Ready(again) = sign_in else {
        panic!("it was offered")
    };
    p.go(again);
    assert_eq!(opened(p.app.effects()).len(), 1);
}

#[test]
fn cancelling_a_sign_in_says_nothing_and_leaves_it_to_try_again() {
    let mut p = at_a_computer();
    p.signs_in();
    let cancel = p.around().signing_in.clone().unwrap().cancel;
    p.press(&cancel);
    assert_eq!(p.around().signing_in, None);
    assert_eq!(p.around().end, None);
    p.signs_in_as(ADA);
    assert_eq!(p.in_front().email, ADA);
}

#[test]
fn a_sign_in_turned_down_says_why_and_is_tried_again_for_the_same_profile() {
    let mut p = at_a_computer();
    p.here.add_profile("work");
    p.signs_in();
    p.w.refuse_sign_in();
    assert!(matches!(p.sign_in_failed(), Some(NotTaken::Said(_))));
    p.w.settle();
    let Some(SignInEnd::Failed { try_again, .. }) = p.around().end.clone() else {
        panic!("{:?}", p.around().end);
    };
    p.press(&try_again);
    assert_eq!(p.around().end, None);
    p.w.approve_sign_in(ADA);
    assert_eq!(p.here.signed_in_as().as_deref(), Some(ADA));
}

#[test]
fn a_failed_sign_in_is_no_longer_said_once_the_profile_is_signed_in() {
    let mut p = at_a_computer();
    p.w.account_service_is_down(true);
    p.signs_in();
    assert!(p.sign_in_failed().is_some());
    p.w.account_service_is_down(false);
    p.here.sign_in(ADA);
    assert_eq!(p.around().end, None);
}

#[test]
fn a_sign_in_goes_on_for_its_own_profile_once_another_is_in_front() {
    let mut p = at_a_computer();
    let work = p.here.add_profile("work");
    p.signs_in();
    p.act(AccountsAct::Switch(ByteKey(work.profile())));
    p.w.approve_sign_in(ADA);
    assert_eq!(p.here.signed_in_as().as_deref(), Some(ADA));
    assert_eq!(work.signed_in_as(), None);
    assert_eq!(p.in_front().profile.0, work.profile());
}

#[test]
fn a_profile_signed_in_elsewhere_shows_its_account_at_once() {
    let mut p = at_a_computer();
    p.here.sign_in(ADA);
    p.w.settle();
    assert_eq!(p.in_front().email, ADA);
}

#[test]
fn a_computers_profile_stays_with_the_account_it_had() {
    let mut p = at_a_computer();
    p.signs_in_as(ADA);
    p.act(AccountsAct::SignOut(ByteKey(p.here.profile())));
    p.signs_in_as(BOB);
    assert!(matches!(p.sign_in_failed(), Some(NotTaken::Said(_))));
    assert_eq!(p.in_front().email, ADA);
    assert_eq!(p.standing(), Standing::SignedOut);
}

#[test]
fn an_account_another_profile_is_signed_in_to_is_refused() {
    let mut p = at_a_computer();
    p.here.add_profile("work").sign_in(ADA);
    p.signs_in_as(ADA);
    assert!(matches!(p.sign_in_failed(), Some(NotTaken::Said(_))));
    assert_eq!(p.standing(), Standing::NoAccount);
}

#[test]
fn an_expired_sign_in_is_said_and_mended_by_signing_back_in() {
    let mut p = at_a_computer();
    p.signs_in_as(ADA);
    assert_eq!(p.in_front().sign_in, Offer::Hidden);
    p.w.end_sign_ins(ADA);
    assert_eq!(p.standing(), Standing::SignInAgain);
    assert_eq!(p.here.agents().len(), 1);
    p.signs_in_as(ADA);
    assert_eq!(p.standing(), Standing::Free);
}

#[test]
fn what_pro_adds_opens_in_the_browser_already_signed_in() {
    let mut p = at_a_computer();
    p.signs_in_as(ADA);
    p.app.effects();
    let get_pro = p.in_front().get_pro.clone();
    p.press(&get_pro);
    let opened = opened(p.app.effects());
    assert!(opened[0].contains(ADA) && opened[0].contains("/offer"));
    p.w.at_account(ADA, |account| account.pays = true);
    assert_eq!(p.standing(), Standing::Pro);
    assert_eq!(p.in_front().get_pro, Offer::Hidden);
}

#[test]
fn a_page_about_pro_that_cannot_open_says_why() {
    let mut p = at_a_computer();
    p.signs_in_as(ADA);
    p.app.effects();
    let get_pro = p.in_front().get_pro.clone();
    p.w.account_service_is_down(true);
    let Offer::Ready(get_pro) = get_pro else {
        panic!("{get_pro:?}")
    };
    p.go(get_pro);
    assert_eq!(opened(p.app.effects()), [""; 0]);
    let problem = p.around().problem.clone().expect("it is said");
    assert_eq!(problem.what, AccountChange::OpenPage);
    p.press(&problem.put_away);
    assert_eq!(p.around().problem, None);
}

// --- signing out ----------------------------------------------------------------

#[test]
fn signing_out_takes_nothing_but_reach() {
    let mut p = at_a_computer();
    p.signs_in_as(ADA);
    let sign_out = p.in_front().sign_out.clone();
    p.press(&sign_out);
    assert_eq!(p.here.signed_in_as(), None);
    assert_eq!(p.standing(), Standing::SignedOut);
    assert_eq!(p.in_front().email, ADA);
    assert_eq!(p.here.agents().len(), 1);
}

#[test]
fn signing_out_needs_no_account_service() {
    let mut p = at_a_computer();
    p.signs_in_as(ADA);
    p.w.account_service_is_down(true);
    let sign_out = p.in_front().sign_out.clone();
    p.press(&sign_out);
    assert_eq!(p.standing(), Standing::SignedOut);
    assert_eq!(p.around().problem, None);
}

#[test]
fn a_sign_out_that_never_arrived_says_so() {
    let mut p = at_a_computer();
    p.signs_in_as(ADA);
    let held = p.w.hold_request(&p.app, Kind::SignOut, p.here);
    let sign_out = p.in_front().sign_out.clone();
    p.press(&sign_out);
    assert_eq!(p.in_front().sign_out, Offer::Disabled(Why::Working));
    p.w.lose(held);
    p.w.settle();
    let problem = p.around().problem.clone().expect("it is said");
    assert_eq!(
        (problem.what, problem.why),
        (AccountChange::SignOut, NotTaken::Lost)
    );
    p.press(&sign_out);
    assert_eq!(p.around().problem, None);
    assert_eq!(p.standing(), Standing::SignedOut);
}

// --- accounts on a phone ------------------------------------------------------------

#[test]
fn the_first_account_takes_over_what_a_phone_did_without_one() {
    let mut p = with_a_phone();
    let studio = p.w.machine("studio");
    p.w.pair(p.here, studio);
    p.adds(ADA);
    assert_eq!(p.in_front().profile.0, p.here.profile());
    assert_eq!(p.in_front().seen.unwrap().devices, 1);
    assert_eq!(p.emails(), [ADA]);
}

#[test]
fn another_account_gets_a_profile_of_its_own_and_comes_in_front() {
    let mut p = with_a_phone();
    p.adds(ADA);
    p.adds(BOB);
    assert_eq!(p.emails(), [ADA, BOB]);
    assert_ne!(p.in_front().profile.0, p.here.profile());
    assert_eq!(p.here.signed_in_as().as_deref(), Some(ADA));
}

#[test]
fn an_account_picked_while_another_is_being_added_stays_in_front() {
    let mut p = with_two_accounts();
    let add = p.page().add.clone();
    p.press(&add);
    let held = p.w.hold_reply(&p.app, Kind::BindProfile, p.here);
    p.browser_returns("eve@example.com");
    p.puts_in_front(BOB);
    p.w.release(held);
    p.w.settle();
    assert_eq!(p.in_front().email, BOB);
    assert_eq!(p.emails(), [ADA, BOB, "eve@example.com"]);
}

#[test]
fn closing_the_browser_says_nothing() {
    let mut p = with_a_phone();
    p.signs_in();
    assert!(p.in_front().signing_in);
    assert_eq!(p.around().signing_in.clone().unwrap().cancel, Offer::Hidden);
    p.hears(AccountNews::SignIn(SignInWent::Cancelled));
    assert_eq!(p.around().signing_in, None);
    assert_eq!(p.around().end, None);
}

#[test]
fn a_sign_in_that_fails_on_a_phone_is_tried_again_for_the_same_account() {
    let mut p = with_two_accounts();
    p.w.end_sign_ins(BOB);
    let sign_in = p.account(BOB).sign_in.clone();
    p.press(&sign_in);
    let hint = Some(BOB.to_owned());
    assert_eq!(p.app.effects(), [Effect::SignIn { hint: hint.clone() }]);
    let why = "amux.sh did not answer".to_owned();
    p.hears(AccountNews::SignIn(SignInWent::Failed(why.clone())));
    let Some(SignInEnd::Failed {
        why: said,
        try_again,
        ..
    }) = p.around().end.clone()
    else {
        panic!("{:?}", p.around().end);
    };
    assert_eq!(said, NotTaken::Said(why));
    p.press(&try_again);
    assert_eq!(p.app.effects(), [Effect::SignIn { hint }]);
}

/// Bob's sign-in ended, and signing back in to it the browser came back
/// with Eve.
fn eve_came_back() -> Person {
    let mut p = with_two_accounts();
    p.w.end_sign_ins(BOB);
    let sign_in = p.account(BOB).sign_in.clone();
    p.press(&sign_in);
    p.app.effects();
    p.browser_returns("eve@example.com");
    assert_eq!(p.emails(), [ADA, BOB], "nobody is added yet");
    p
}

#[test]
fn an_account_that_came_back_for_another_is_kept_if_they_say_so() {
    let mut p = eve_came_back();
    let Some(SignInEnd::SomebodyElse {
        wanted, came, keep, ..
    }) = p.around().end.clone()
    else {
        panic!("{:?}", p.around().end);
    };
    assert_eq!((wanted.as_str(), came.as_str()), (BOB, "eve@example.com"));
    p.press(&keep);
    assert_eq!(p.emails(), [ADA, BOB, "eve@example.com"]);
    assert_eq!(p.in_front().email, "eve@example.com");
    assert_eq!(p.account(BOB).standing, Standing::SignInAgain);
}

#[test]
fn an_account_that_came_back_for_another_is_let_go_if_they_say_so() {
    let mut p = eve_came_back();
    let Some(SignInEnd::SomebodyElse { let_go, .. }) = p.around().end.clone() else {
        panic!("{:?}", p.around().end);
    };
    p.press(&let_go);
    assert_eq!(p.around().end, None);
    assert!(matches!(p.app.effects()[..], [Effect::EndSession { .. }]));
    assert_eq!(p.emails(), [ADA, BOB]);
}

#[test]
fn a_sign_in_approved_after_the_phone_stopped_waiting_is_finished() {
    let mut p = with_a_phone();
    p.signs_in();
    p.hears(AccountNews::SignIn(SignInWent::Cancelled));
    p.browser_returns(ADA);
    assert_eq!(p.in_front().email, ADA);
}

#[test]
fn a_sign_in_the_phone_was_closed_under_is_finished_as_it_opens() {
    let mut p = with_a_phone();
    let config = DeskConfig {
        holder: Holder::App,
        ..DeskConfig::default()
    };
    let opened = p.w.attach_with::<DeskCore>(p.here, config);
    p.app = opened;
    p.browser_returns(ADA);
    assert_eq!(p.in_front().email, ADA);
}

#[test]
fn signing_out_of_one_account_leaves_the_others_and_the_one_in_front() {
    let mut p = with_two_accounts();
    let sign_out = p.in_front().sign_out.clone();
    p.press(&sign_out);
    assert_eq!(p.in_front().email, ADA);
    assert_eq!(p.standing(), Standing::SignedOut);
    assert_eq!(p.account(BOB).standing, Standing::Free);
    assert!(matches!(p.account(ADA).sign_in, Offer::Ready(_)));
}

// --- taking an account off a phone ------------------------------------------------------

#[test]
fn an_account_is_taken_off_a_phone_only_once_they_say_so() {
    let mut p = with_two_accounts();
    let remove = p.account(ADA).remove.clone();
    p.press(&remove);
    let LeavingQuestion::Remove { email, cancel, .. } = p.question().clone() else {
        panic!("{:?}", p.question());
    };
    assert_eq!(email, ADA);
    p.press(&cancel);
    assert_eq!(p.emails(), [ADA, BOB]);
    p.press(&remove);
    let LeavingQuestion::Remove { remove, .. } = p.question().clone() else {
        panic!("{:?}", p.question());
    };
    p.press(&remove);
    assert_eq!(p.emails(), [BOB]);
    assert_eq!(p.in_front().email, BOB);
}

#[test]
fn one_signed_in_comes_in_front_when_the_one_there_goes() {
    let mut p = with_two_accounts();
    p.adds("eve@example.com");
    let sign_out = p.account(ADA).sign_out.clone();
    p.press(&sign_out);
    let remove = p.in_front().remove.clone();
    p.press(&remove);
    p.act(AccountsAct::Confirm);
    assert_eq!(p.in_front().email, BOB);
}

#[test]
fn a_phone_whose_only_account_goes_is_as_new() {
    let mut p = with_a_phone();
    p.adds(ADA);
    let remove = p.in_front().remove.clone();
    p.press(&remove);
    p.act(AccountsAct::Confirm);
    assert_eq!(p.emails(), [""]);
    assert_ne!(p.in_front().profile.0, p.here.profile());
    assert_eq!(p.standing(), Standing::NoAccount);
    assert!(matches!(p.in_front().sign_in, Offer::Ready(_)));
}

#[test]
fn an_account_that_could_not_be_taken_off_says_so_and_stays() {
    let mut p = with_two_accounts();
    let held = p.w.hold_request(&p.app, Kind::DeleteProfile, p.here);
    let remove = p.account(ADA).remove.clone();
    p.press(&remove);
    p.act(AccountsAct::Confirm);
    assert_eq!(p.account(ADA).remove, Offer::Disabled(Why::Working));
    p.w.lose(held);
    p.w.settle();
    let problem = p.around().problem.clone().expect("it is said");
    assert_eq!(problem.what, AccountChange::Remove);
    assert_eq!(p.emails(), [ADA, BOB]);
}

// --- deleting an account ------------------------------------------------------------

#[test]
fn a_computer_offers_no_deletion_of_the_account_its_daemon_holds() {
    let mut p = at_a_computer();
    p.here.sign_in(ADA);
    p.w.settle();
    assert!(matches!(p.in_front().sign_out, Offer::Ready(_)));
    assert_eq!(p.in_front().delete, Offer::Hidden);
}

#[test]
fn an_account_is_deleted_only_with_its_own_email_typed() {
    let mut p = with_two_accounts();
    p.asks_to_delete(ADA, BOB);
    assert_eq!(p.deletion().0, Offer::Disabled(Why::NotFilledIn));
    p.act(AccountsAct::Confirm);
    assert_eq!(p.app.effects(), []);
    p.app
        .write_over(&FieldId::AccountEmail, " Ada@Example.com ");
    assert!(matches!(p.deletion().0, Offer::Ready(_)));
}

#[test]
fn a_deleted_account_leaves_the_phone_once_its_service_says_it_is_gone() {
    let mut p = with_two_accounts();
    p.asks_to_delete(ADA, ADA);
    p.confirms_deletion();
    assert_eq!(
        p.app.effects(),
        [Effect::DeleteAccount {
            profile: ByteKey(p.here.profile()),
            email: ADA.to_owned(),
        }]
    );
    assert_eq!(p.emails(), [ADA, BOB]);
    p.hears(AccountNews::Deletion(DeletionWent::Deleted));
    assert_eq!(p.emails(), [BOB]);
    assert_eq!(p.page().question, None);
}

#[test]
fn a_deletion_that_was_sent_cannot_be_put_away() {
    let mut p = with_two_accounts();
    p.asks_to_delete(ADA, ADA);
    p.confirms_deletion();
    let LeavingQuestion::Delete { cancel, delete, .. } = p.question() else {
        panic!("{:?}", p.question());
    };
    assert_eq!(*cancel, Offer::Disabled(Why::Working));
    assert_eq!(*delete, Offer::Disabled(Why::Working));
    p.act(AccountsAct::PutAwayQuestion);
    p.act(AccountsAct::Delete(p.account(BOB).profile.clone()));
    let LeavingQuestion::Delete { email, .. } = p.question() else {
        panic!("{:?}", p.question());
    };
    assert_eq!(email, ADA);
}

#[test]
fn an_account_whose_subscription_renews_is_kept_and_says_where_to_stop_it() {
    let mut p = with_two_accounts();
    p.asks_to_delete(ADA, ADA);
    p.confirms_deletion();
    p.app.effects();
    p.hears(AccountNews::Deletion(DeletionWent::Renews {
        at: Seller::AppStore,
        url: "https://apple.example/subscriptions".to_owned(),
    }));
    let LeavingQuestion::Renews { at, stop, .. } = p.question().clone() else {
        panic!("{:?}", p.question());
    };
    assert_eq!(at, Seller::AppStore);
    p.press(&stop);
    assert_eq!(
        opened(p.app.effects()),
        ["https://apple.example/subscriptions"]
    );
    assert_eq!(p.app.written(&FieldId::AccountEmail).text, ADA);
    assert!(matches!(p.deletion().0, Offer::Ready(_)));
}

#[test]
fn a_refused_deletion_says_why_and_leaves_the_account() {
    let mut p = with_two_accounts();
    p.asks_to_delete(ADA, ADA);
    p.confirms_deletion();
    let why = "not today".to_owned();
    p.hears(AccountNews::Deletion(DeletionWent::Refused(why.clone())));
    assert_eq!(p.deletion().1, Some(DeletionFailure::Refused(why)));
    assert_eq!(p.emails(), [ADA, BOB]);
}

#[test]
fn a_deletion_nobody_answered_counts_as_done_once_the_account_is_unknown() {
    let mut p = with_two_accounts();
    p.asks_to_delete(ADA, ADA);
    p.confirms_deletion();
    p.hears(AccountNews::Deletion(DeletionWent::Lost));
    assert_eq!(p.deletion().1, Some(DeletionFailure::CouldNotTell));
    p.confirms_deletion();
    p.hears(AccountNews::Deletion(DeletionWent::Unrecognised));
    assert_eq!(p.emails(), [BOB]);
}

#[test]
fn an_account_its_service_does_not_know_is_not_taken_for_deleted() {
    let mut p = with_two_accounts();
    p.asks_to_delete(ADA, ADA);
    p.confirms_deletion();
    p.hears(AccountNews::Deletion(DeletionWent::Unrecognised));
    assert_eq!(p.deletion().1, Some(DeletionFailure::Unrecognised));
    assert_eq!(p.emails(), [ADA, BOB]);
}

#[test]
fn asking_about_another_account_starts_with_nothing_typed() {
    let mut p = with_two_accounts();
    p.asks_to_delete(ADA, ADA);
    let delete = p.account(BOB).delete.clone();
    p.press(&delete);
    assert_eq!(p.app.written(&FieldId::AccountEmail).text, "");
}
