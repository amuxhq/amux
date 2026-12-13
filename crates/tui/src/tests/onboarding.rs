//! Onboarding's screens, the settings screen, home's offer to finish
//! setting up and the new-agent picker's folders: what each key asks the
//! app to do, and what each screen says.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ui_view::SetupStep;
use wire::StepState;
use wire::answer_onboarding_request::Answer;

use super::*;
use crate::onboarding::{Onboarding, SetupEffect};
use crate::pair::PairAct;
use crate::settings_screen::{SettingsEffect, SettingsScreen};
use crate::setup_scenes::{self as scenes, NOW, PHONE, SetupScene};

fn screen(scene: &mut SetupScene, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| scene.draw(frame, frame.area(), theme()))
        .unwrap();
    text(terminal.backend().buffer())
}

fn settings_text(screen: &mut SettingsScreen, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| screen.draw(frame, frame.area(), None, theme()))
        .unwrap();
    text(terminal.backend().buffer())
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn press(scene: &mut SetupScene, code: KeyCode) -> Vec<SetupEffect> {
    let fleet = scene.fleet.clone();
    scene.onboarding.key(key(code), &fleet)
}

fn shown(step: SetupStep) -> SetupEffect {
    SetupEffect::Answer(Answer::Shown(step.id() as i32))
}

fn skip(step: SetupStep) -> SetupEffect {
    SetupEffect::Answer(Answer::Skip(step.id() as i32))
}

/// The lines holding a drawn QR code: block characters and nothing else.
fn code_rows(screen: &str) -> usize {
    screen
        .lines()
        .filter(|line| {
            let blocks = line.chars().filter(|c| "█▀▄".contains(*c)).count();
            blocks > 10
        })
        .count()
}

#[test]
fn a_first_run_shows_a_code_to_scan() {
    let fleet = scenes::fleet(false);
    let (_, effects) = Onboarding::open(
        SetupStep::PairPhone,
        false,
        scenes::steps([StepState::Needed; 6]),
        scenes::settings(),
        "Mac",
        b"desk",
        false,
        &fleet,
    );
    assert_eq!(
        effects,
        [
            shown(SetupStep::PairPhone),
            SetupEffect::Pair(PairAct::ShowCode { introduce: true })
        ]
    );
    let mut scene = scenes::pair();
    let drawn = screen(&mut scene, 110, 34);
    assert!(!drawn.contains("iPhone"), "phone, never iPhone: {drawn}");
    assert!(
        drawn.contains("With your phone's camera. No app yet?"),
        "{drawn}"
    );
    assert!(drawn.contains("Store or Google Play."), "{drawn}");
    assert!(drawn.contains("Press Pair next to desk."), "{drawn}");
    assert!(
        !drawn.contains("account") && !drawn.contains("Sign"),
        "a phone nearby needs no account: {drawn}"
    );
}

/// A window with room shows the whole pairing code, which pairs a phone
/// that scans it; a usual 80 by 24 one, the code of the
/// page alone, which still sends the phone to the App Store; a small one
/// says how much room the code needs. The whole code of a realistic
/// invitation, with the device's name, is QR version 6: 41 modules, 45
/// columns by 23 rows with its margin.
#[test]
fn the_qr_code_fits_the_window_or_it_says_how_to_make_room() {
    assert_eq!(scenes::LINK.len(), 121);
    let whole = crate::qr::Code::encode(scenes::LINK).unwrap().cells();
    assert_eq!(whole, (45, 23));
    let page = crate::qr::Code::encode("https://amux.sh/p")
        .unwrap()
        .cells();
    let mut scene = scenes::pair();
    for size in [(110, 34), (140, 60)] {
        let roomy = screen(&mut scene, size.0, size.1);
        assert_eq!(code_rows(&roomy), whole.1, "{roomy}");
        assert!(
            roomy.contains("Scan the QR code") && roomy.contains("Or ask from the app"),
            "{roomy}"
        );
        assert!(!roomy.contains("Get the app"), "{roomy}");
    }
    let usual = screen(&mut scene, 80, 24);
    assert_eq!(code_rows(&usual), page.1, "{usual}");
    assert!(
        usual.contains("Get the app") && usual.contains("Google Play"),
        "{usual}"
    );
    assert!(usual.contains("Pair from the app"), "{usual}");
    assert!(!usual.contains("Make this window"));
    let small = screen(&mut scene, 60, 24);
    assert_eq!(code_rows(&small), 0, "{small}");
    assert!(
        small.contains("Make this window at least 67 columns wide and 22 rows"),
        "{small}"
    );
    for drawn in [&usual, &small] {
        assert!(drawn.contains("press Pair next to desk."), "{drawn}");
    }
}

/// On a machine with other devices the number comes with a tick to pair the
/// phone with them too, which space turns, and what comes next says so.
#[test]
fn a_phone_that_asks_can_be_paired_with_the_others_too() {
    let mut scene = scenes::pair_asked_others();
    let drawn = screen(&mut scene, 80, 24);
    for words in [
        "731 206",
        "[x] Also pair it with studio and winvm",
        "Each when it’s next on",
        "space toggle",
    ] {
        assert!(drawn.contains(words), "{words}\n{drawn}");
    }
    assert_eq!(press(&mut scene, KeyCode::Char(' ')), []);
    let drawn = screen(&mut scene, 80, 24);
    assert!(drawn.contains("[ ] Also pair it with"), "{drawn}");
    press(&mut scene, KeyCode::Char(' '));
    let will = "studio and winvm will pair with it when they’re next on.";
    let SetupEffect::Pair(PairAct::Answer {
        answer, will: said, ..
    }) = press(&mut scene, KeyCode::Char('y')).remove(0)
    else {
        panic!("y answers the ask");
    };
    use wire::answer_ask_request::Answer;
    assert_eq!(answer, Answer::Pair(wire::PairYes { introduce: true }));
    assert_eq!(said.as_deref(), Some(will));
    let fleet = scenes::fleet(true);
    scene.onboarding.answered(b"ask", None, &fleet, NOW);
    let drawn = screen(&mut scene, 80, 24);
    assert!(drawn.contains(will), "{drawn}");
}

/// A phone that has amux asks rather than scans: its number takes the
/// code's place, and answering it ends the step or brings the code back.
#[test]
fn a_phone_that_asks_shows_its_number_in_place_of_the_code() {
    use wire::answer_ask_request::Answer as AskAnswer;
    let answer = |answer| {
        SetupEffect::Pair(PairAct::Answer {
            profile: b"profile".to_vec(),
            token: b"ask".to_vec(),
            answer,
            will: None,
        })
    };
    let yes = answer(AskAnswer::Pair(wire::PairYes { introduce: false }));
    let no = answer(AskAnswer::No(wire::PairNo { ignore: false }));
    let mut scene = scenes::pair_asked();
    let drawn = screen(&mut scene, 80, 24);
    assert!(
        drawn.contains(&format!("{PHONE} wants to pair")) && drawn.contains("731 206"),
        "{drawn}"
    );
    assert!(drawn.contains("y they match   n not now"), "{drawn}");
    assert_eq!(code_rows(&drawn), 0, "{drawn}");
    // Enter is not a yes: nobody agrees to a number by pressing on.
    assert_eq!(press(&mut scene, KeyCode::Enter), []);

    assert_eq!(press(&mut scene, KeyCode::Char('n')), [no]);
    assert!(code_rows(&screen(&mut scene, 110, 34)) > 0);

    // Said yes here, the step waits for the phone's own, and why it came to
    // nothing shows beside the code.
    let mut scene = scenes::pair_asked();
    assert_eq!(
        press(&mut scene, KeyCode::Char('y')),
        std::slice::from_ref(&yes)
    );
    let drawn = screen(&mut scene, 80, 24);
    assert!(drawn.contains(&format!("Waiting for {PHONE}…")), "{drawn}");
    let fleet = scenes::fleet(true);
    let refused = Some(ui_view::PairEnd::SaidNo);
    assert_eq!(scene.onboarding.answered(b"ask", refused, &fleet, NOW), []);
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains(&format!("{PHONE} said no.")), "{drawn}");
    assert!(code_rows(&drawn) > 0, "{drawn}");

    let mut scene = scenes::pair_asked();
    press(&mut scene, KeyCode::Char('y'));
    let effects = scene.onboarding.answered(b"ask", None, &fleet, NOW);
    assert_eq!(effects[0], SetupEffect::Pair(PairAct::Stop), "{effects:?}");
    assert_eq!(scene.onboarding.step, SetupStep::KeepReachable);

    // Answered in the Mac app instead, the step ends the same way.
    let mut scene = scenes::pair_asked();
    scene.onboarding.asks_changed(Vec::new(), &fleet, NOW);
    assert_eq!(scene.onboarding.step, SetupStep::KeepReachable);

    // Another profile's ask is not this step's.
    let mut scene = scenes::pair();
    let mut other = scenes::ask();
    other.profile_id = b"work".to_vec();
    scene.onboarding.asks_changed(vec![other], &fleet, NOW);
    assert!(code_rows(&screen(&mut scene, 110, 34)) > 0);
}

/// A terminal can be any size, down to one cell: every screen draws in each.
#[test]
fn every_screen_draws_at_any_size() {
    let scenes: [fn() -> SetupScene; 15] = [
        scenes::pair_asked,
        scenes::welcome,
        scenes::welcome_rename,
        scenes::pair,
        scenes::pair_cant_find,
        scenes::pair_over_ssh,
        scenes::pair_through_account,
        scenes::pair_account_first_tailscale,
        scenes::pair_free_plan,
        scenes::paired,
        scenes::sign_in,
        scenes::sign_in_over_ssh,
        scenes::sign_in_phone,
        scenes::repositories,
        scenes::repositories_add,
    ];
    for scene in scenes {
        let mut scene = scene();
        for width in (1..=120).step_by(9) {
            for height in (1..=44).step_by(6) {
                screen(&mut scene, width, height);
            }
        }
    }
}

#[test]
fn the_machine_is_renamed_from_welcome() {
    let mut scene = scenes::welcome_rename();
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains("Name      ▎ studio"), "{drawn}");
    assert!(drawn.contains("enter save"), "{drawn}");
    assert_eq!(
        press(&mut scene, KeyCode::Enter),
        [SetupEffect::Rename("studio".into())]
    );
    assert!(screen(&mut scene, 110, 34).contains("studio   as your phone will see it"));
}

/// Welcome says which agents can start here and asks about reports; usage
/// counts are said once, under it, and left to Settings.
#[test]
fn welcome_shows_readiness_and_asks_about_reports() {
    let mut scene = scenes::welcome();
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains("Welcome to amux"), "{drawn}");
    assert!(
        drawn.contains("● Welcome   ○ Phone   ○ Account   ○ Repositories"),
        "{drawn}"
    );
    assert!(drawn.contains("Claude    2.1.340   ✓ signed in"), "{drawn}");
    assert!(
        drawn.contains("Codex     —         ○ not installed   developers.openai.com/codex/cli"),
        "{drawn}"
    );
    assert!(
        drawn.contains("It never includes your chats, code or file names."),
        "{drawn}"
    );
    assert!(
        drawn.contains("amux counts how it's used, never what you write. Settings turns it off."),
        "{drawn}"
    );
    assert!(!drawn.contains("sign in"), "nothing asks for one: {drawn}");
    press(&mut scene, KeyCode::Char(' '));
    assert_eq!(
        press(&mut scene, KeyCode::Enter),
        [SetupEffect::Confirm {
            settings: Box::new(wire::UpdateSettingsRequest {
                auto_reports: Some(true),
                ..Default::default()
            }),
            step: Some(SetupStep::Welcome),
        }]
    );
    let fleet = scene.fleet.clone();
    assert_eq!(
        scene.onboarding.confirmed(SetupStep::Welcome, &fleet),
        [
            shown(SetupStep::PairPhone),
            SetupEffect::Pair(PairAct::ShowCode { introduce: true })
        ],
        "nearby, the phone comes next"
    );
}

/// Half a minute with no phone: the causes and the account route, while
/// the code keeps working; taking the route signs in next.
#[test]
fn a_phone_that_cannot_find_the_machine_is_offered_the_way_round() {
    let mut scene = scenes::pair();
    assert!(!screen(&mut scene, 110, 40).contains("can't find"));
    let due = scene.onboarding.due_at().expect("the way round is due");
    assert!(due <= NOW + 30_000, "{due}");
    let mut scene = scenes::pair_cant_find();
    let drawn = screen(&mut scene, 110, 40);
    assert!(drawn.contains("Phone can't find this Mac?"), "{drawn}");
    assert!(drawn.contains("VPN"), "{drawn}");
    assert!(drawn.contains("a pair through my account"), "{drawn}");
    assert!(drawn.contains("needs Pro."), "what it costs: {drawn}");
    assert!(code_rows(&drawn) > 0, "the code stays: {drawn}");
    let signs_in = [SetupEffect::Pair(PairAct::Stop), shown(SetupStep::SignIn)];
    assert_eq!(press(&mut scene, KeyCode::Char('a')), signs_in);
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains("Pair from anywhere"), "{drawn}");
    assert!(
        drawn.contains("● Account   ○ Phone"),
        "the account comes first now: {drawn}"
    );
    // Put off, the phone still pairs with the code, and the account is
    // still offered.
    press(&mut scene, KeyCode::Esc);
    assert_eq!(scene.onboarding.step, SetupStep::PairPhone);
    scene.news(scenes::code());
    let drawn = screen(&mut scene, 110, 34);
    assert!(code_rows(&drawn) > 0, "{drawn}");
    assert!(!drawn.contains("Under Devices"), "{drawn}");
    let mut now = scenes::steps([StepState::Needed; 6]);
    now.steps[3].state = StepState::Skipped as i32;
    let fleet = scene.fleet.clone();
    scene.onboarding.steps_changed(now, &fleet);
    assert_eq!(press(&mut scene, KeyCode::Char('a')), signs_in);
}

/// Over SSH the account comes first, and is optional; signed in, the phone
/// pairs through it, and no code that could not work is drawn.
#[test]
fn over_ssh_the_phone_pairs_through_the_account() {
    let fleet = scenes::fleet(false);
    let mut now = scenes::steps([StepState::Needed; 6]);
    now.steps[0].state = StepState::Done as i32;
    let (onboarding, effects) = Onboarding::open(
        SetupStep::SignIn,
        false,
        now,
        scenes::settings(),
        "Mac",
        b"desk",
        true,
        &fleet,
    );
    assert_eq!(effects, [shown(SetupStep::SignIn)]);
    let mut scene = SetupScene { onboarding, fleet };
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains("Reach desk from anywhere"), "{drawn}");
    assert!(
        drawn.contains("Optional. You're connected over SSH"),
        "{drawn}"
    );
    assert!(
        drawn.contains("Pro, same account on both"),
        "what it costs: {drawn}"
    );
    assert!(
        drawn.contains("✓ Welcome   ● Account   ○ Phone   ○ Repositories"),
        "{drawn}"
    );
    let mut scene = scenes::pair_through_account();
    let drawn = screen(&mut scene, 110, 34);
    assert!(
        drawn.contains("Open amux on your phone, signed in"),
        "{drawn}"
    );
    assert!(drawn.contains("Compare the number both show"), "{drawn}");
    assert_eq!(code_rows(&drawn), 0, "{drawn}");
    // Welcome names the machine, not "this Mac", and asks for no account.
    let drawn = screen(&mut scenes::welcome_over_ssh(), 80, 24);
    assert!(
        drawn.contains("Agents run on desk.") && !drawn.contains("SSH"),
        "{drawn}"
    );
    // Signing in over SSH shows the link as a code for the phone's camera,
    // in a usual window too; one too small for it says where to go.
    let mut scene = scenes::sign_in_over_ssh();
    for (width, height) in [(110, 50), (80, 24)] {
        let drawn = screen(&mut scene, width, height);
        assert!(drawn.contains("There's no browser over SSH"), "{drawn}");
        assert!(drawn.contains("WDJB-MJHT"), "{drawn}");
        assert!(drawn.contains("Waiting for you to sign in…"), "{drawn}");
        assert!(code_rows(&drawn) > 0, "{drawn}");
    }
    let drawn = screen(&mut scene, 60, 24);
    assert_eq!(code_rows(&drawn), 0, "{drawn}");
    assert!(drawn.contains("On your phone or laptop, go to"), "{drawn}");
    assert!(drawn.contains("https://amux.sh/device"), "{drawn}");
}

/// Over SSH with the account put off, a phone on the machine's network
/// still pairs with the code; the steps that need an account are not shown.
#[test]
fn over_ssh_without_an_account_the_phone_pairs_with_the_code() {
    let mut scene = scenes::pair_over_ssh();
    for (width, height) in [(110, 34), (80, 24)] {
        let drawn = screen(&mut scene, width, height);
        assert!(code_rows(&drawn) > 0, "{drawn}");
        assert!(
            drawn.contains("Your phone has to be on desk's network."),
            "{drawn}"
        );
        assert!(!drawn.contains("Under Devices"), "{drawn}");
        assert!(drawn.contains("✓ Welcome   ○ Account   ● Phone"), "{drawn}");
        assert!(drawn.contains("a pair through my account"), "{drawn}");
    }
    assert_eq!(
        press(&mut scene, KeyCode::Char('a')),
        [SetupEffect::Pair(PairAct::Stop), shown(SetupStep::SignIn)]
    );
}

/// On the free plan the relay connects no phone, so pairing says what works
/// on the machine's own network and what needs Pro.
#[test]
fn on_the_free_plan_pairing_says_what_needs_pro() {
    let drawn = screen(&mut scenes::pair_free_plan(), 80, 24);
    assert!(
        drawn.contains("jordan@example.com is on the free plan"),
        "{drawn}"
    );
    assert!(
        drawn.contains("On desk's network    Press Pair on desk under Devices"),
        "{drawn}"
    );
    assert!(drawn.contains("Get Pro at amux.sh/offer"), "{drawn}");
    let pro = screen(&mut scenes::pair_through_account(), 80, 24);
    assert!(!pro.contains("Pro"), "{pro}");
}

/// Signed in on a machine on Tailscale: the code for a phone there too,
/// where it fits, and how to see it where it doesn't.
#[test]
fn on_tailscale_the_code_shows_beside_the_account_steps() {
    let mut scene = scenes::pair_account_first_tailscale();
    let drawn = screen(&mut scene, 87, 33);
    assert_eq!(code_rows(&drawn), 23, "{drawn}");
    assert!(drawn.contains("Under Devices, press Pair on"), "{drawn}");
    let drawn = screen(&mut scene, 80, 24);
    assert_eq!(code_rows(&drawn), 0, "{drawn}");
    assert!(
        drawn.contains("at least 87 columns wide and 33 rows tall"),
        "{drawn}"
    );
}

/// Escape while the browser is open gives up that sign-in and stays on the
/// account step; pressed again, it puts the step off.
#[test]
fn escape_cancels_a_sign_in_before_it_skips_the_step() {
    let mut scene = scenes::sign_in_waiting();
    assert!(screen(&mut scene, 80, 24).contains("esc cancel"));
    assert_eq!(press(&mut scene, KeyCode::Esc), [SetupEffect::CancelSignIn]);
    let drawn = screen(&mut scene, 80, 24);
    assert!(drawn.contains("Reach this Mac from anywhere"), "{drawn}");
    let effects = press(&mut scene, KeyCode::Esc);
    assert_eq!(
        effects,
        [skip(SetupStep::SignIn), shown(SetupStep::Repositories)]
    );
}

#[test]
fn paired_it_asks_to_keep_the_machine_connected_and_applies_both_choices() {
    let mut scene = scenes::paired();
    assert_eq!(scene.onboarding.step, SetupStep::KeepReachable);
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains(&format!("✓ Paired with {PHONE}")), "{drawn}");
    assert!(drawn.contains("[x] Start amux when you log in"), "{drawn}");
    assert!(
        drawn.contains("[x] Keep this Mac awake while it's plugged in"),
        "{drawn}"
    );
    let confirm = |start_at_login, keep_awake| SetupEffect::Confirm {
        settings: Box::new(wire::UpdateSettingsRequest {
            start_at_login,
            keep_awake: Some(keep_awake),
            ..Default::default()
        }),
        step: Some(SetupStep::KeepReachable),
    };
    // Space on the first changes starting at login.
    press(&mut scene, KeyCode::Char(' '));
    assert_eq!(
        press(&mut scene, KeyCode::Enter),
        [confirm(Some(false), true)]
    );
    // Without a supervisor there is no starting at login to ask about.
    let mut scene = scenes::paired();
    let mut settings = scenes::settings();
    settings.start_at_login = None;
    scene.onboarding.settings_changed(settings);
    let drawn = screen(&mut scene, 110, 34);
    assert!(!drawn.contains("Start amux when you log in"), "{drawn}");
}

/// A code that arrives after the screen was left belongs to no screen.
#[test]
fn a_code_made_after_the_screen_was_left_is_not_kept() {
    let mut scene = scenes::pair();
    press(&mut scene, KeyCode::Esc);
    assert_eq!(scene.onboarding.step, SetupStep::KeepReachable);
    scene.news(scenes::code());
    assert_eq!(scene.onboarding.due_at(), None);
    assert_eq!(code_rows(&screen(&mut scene, 110, 34)), 0);
}

#[test]
fn later_skips_each_step_in_turn_and_the_last_goes_home() {
    let mut scene = scenes::pair();
    let effects = press(&mut scene, KeyCode::Esc);
    assert_eq!(
        effects,
        [
            skip(SetupStep::PairPhone),
            SetupEffect::Pair(PairAct::Stop),
            shown(SetupStep::KeepReachable),
        ]
    );
    let effects = press(&mut scene, KeyCode::Esc);
    assert_eq!(
        effects,
        [skip(SetupStep::KeepReachable), shown(SetupStep::SignIn)]
    );
    let mut last = scenes::repositories();
    assert_eq!(
        press(&mut last, KeyCode::Esc),
        [skip(SetupStep::Repositories), SetupEffect::Home],
        "the first agent is home's card, not a screen"
    );
}

#[test]
fn signing_in_offers_the_phone_just_paired_the_account_when_ticked() {
    let mut scene = scenes::sign_in();
    assert_eq!(scene.onboarding.step, SetupStep::SignIn);
    let drawn = screen(&mut scene, 110, 34);
    assert!(
        drawn.contains(&format!("[x] Also sign in {PHONE}")),
        "{drawn}"
    );
    assert_eq!(press(&mut scene, KeyCode::Enter), [SetupEffect::SignIn]);
    let mut waiting = scenes::sign_in_waiting();
    let drawn = screen(&mut waiting, 110, 34);
    assert!(
        drawn.contains("Check that your browser shows this code")
            && drawn.contains("WDJB-MJHT")
            && !drawn.contains("amux.sh/device"),
        "{drawn}"
    );
    let drawn = screen(&mut scenes::sign_in_unopened(), 110, 34);
    assert!(drawn.contains("The browser didn't open here"), "{drawn}");
    assert!(
        drawn.contains("https://amux.sh/device") && drawn.contains("WDJB-MJHT"),
        "where to go and the code, when the browser did not open: {drawn}"
    );
    let fleet = waiting.fleet.clone();
    let effects = waiting.onboarding.signed_in(&fleet);
    assert_eq!(
        effects,
        [
            SetupEffect::OfferSignIn(b"phone".to_vec()),
            shown(SetupStep::Repositories),
        ]
    );
    // Unticked, the phone is not offered the account.
    let mut scene = scenes::sign_in();
    press(&mut scene, KeyCode::Char(' '));
    press(&mut scene, KeyCode::Enter);
    let fleet = scene.fleet.clone();
    let effects = scene.onboarding.signed_in(&fleet);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, SetupEffect::OfferSignIn(_))),
        "{effects:?}"
    );
}

/// Everything but the phone was set up before: pairing it later asks none
/// of it again, and offers the phone this machine's account when the phone
/// says it is signed out.
#[test]
fn a_phone_paired_later_is_offered_the_account_and_nothing_done_is_asked_again() {
    let mut scene = scenes::paired_later();
    assert_eq!(scene.onboarding.step, SetupStep::PairPhone);
    assert!(
        screen(&mut scene, 110, 34).contains("Your phone is pairing…"),
        "until the phone says whether it is signed in"
    );
    let offered = SetupEffect::Answer(Answer::SignInOfferShown(wire::OfferRole::Offerer as i32));
    let signed_out = scenes::fleet(true);
    assert_eq!(
        scene.onboarding.fleet_changed(&signed_out, NOW),
        [
            SetupEffect::Pair(PairAct::Stop),
            shown(SetupStep::SignIn),
            offered.clone(),
        ]
    );
    let drawn = screen(&mut scene, 110, 34);
    assert!(
        drawn.contains(&format!("Sign in {PHONE} too?"))
            && drawn.contains("signed in as jordan@example.com"),
        "{drawn}"
    );
    // The steps served again do not end the screen: it was done before.
    let steps = scenes::steps([StepState::Done; 6]);
    assert_eq!(scene.onboarding.steps_changed(steps, &signed_out), []);
    assert_eq!(
        scene.onboarding.key(key(KeyCode::Enter), &signed_out),
        [
            SetupEffect::OfferSignIn(b"phone".to_vec()),
            SetupEffect::Home,
        ]
    );

    // Later offers nothing, and skips nothing that was done.
    let mut scene = scenes::sign_in_phone();
    assert_eq!(press(&mut scene, KeyCode::Esc), [SetupEffect::Home]);

    // A phone already signed in: home, saying it paired.
    let mut scene = scenes::paired_later();
    let mut signed_in = scenes::fleet(false);
    let mut phone = scenes::fleet(true).host(b"phone").cloned().unwrap();
    phone.host.as_mut().unwrap().account_signed_in = Some(true);
    signed_in.update(ui_state::FleetMsg::Event(Box::new(wire::InventoryEvent {
        of: Some(wire::inventory_event::Of::Host(phone)),
    })));
    assert_eq!(
        scene.onboarding.fleet_changed(&signed_in, NOW),
        [
            SetupEffect::Pair(PairAct::Stop),
            SetupEffect::Home,
            SetupEffect::Paired {
                phone: PHONE.into(),
                will: None,
            },
        ]
    );

    // A phone that never says is asked about once the wait is over.
    let mut scene = scenes::paired_later();
    let silent = scenes::fleet(false);
    let due = scene.onboarding.due_at().expect("the wait ends");
    assert_eq!(scene.onboarding.tick(due - 1, &silent), []);
    assert_eq!(
        scene.onboarding.tick(due, &silent),
        [
            SetupEffect::Pair(PairAct::Stop),
            shown(SetupStep::SignIn),
            offered
        ]
    );
}

#[test]
fn a_phone_signed_in_first_offers_its_account_and_no_offer_page_opens() {
    let mut scene = scenes::sign_in_offer();
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains("Sign in as jordan@example.com?"), "{drawn}");
    assert!(drawn.contains("n use another account"), "{drawn}");
    // Counted once as shown, however often the offers move.
    let offers = vec![wire::SignInOffer {
        host_id: b"phone".to_vec(),
        host_name: PHONE.into(),
        email: "jordan@example.com".into(),
        account_name: "Jordan".into(),
    }];
    assert_eq!(scene.onboarding.offers_changed(offers), []);
    assert_eq!(
        press(&mut scene, KeyCode::Enter),
        [SetupEffect::AnswerOffer {
            host_id: b"phone".to_vec(),
            accept: true,
        }]
    );
    let fleet = scene.fleet.clone();
    let effects = scene.onboarding.offer_answered(true, &fleet);
    assert_eq!(effects, [shown(SetupStep::Repositories)]);
    // Not now: the browser sign-in is offered in its place.
    let mut scene = scenes::sign_in_offer();
    assert_eq!(
        press(&mut scene, KeyCode::Char('n')),
        [SetupEffect::AnswerOffer {
            host_id: b"phone".to_vec(),
            accept: false,
        }]
    );
    assert!(screen(&mut scene, 110, 34).contains("enter sign in   esc later"));
}

#[test]
fn the_shown_offer_is_counted_for_the_side_it_is_on() {
    let fleet = scenes::fleet(true);
    let steps = scenes::steps([
        StepState::Done,
        StepState::Done,
        StepState::Done,
        StepState::Needed,
        StepState::Needed,
        StepState::Needed,
    ]);
    let (mut onboarding, effects) = Onboarding::open(
        SetupStep::SignIn,
        false,
        steps,
        scenes::settings(),
        "Mac",
        b"desk",
        false,
        &fleet,
    );
    assert_eq!(effects, [shown(SetupStep::SignIn)], "nothing to offer yet");
    let effects = onboarding.offers_changed(vec![wire::SignInOffer {
        host_id: b"phone".to_vec(),
        ..Default::default()
    }]);
    assert_eq!(
        effects,
        [SetupEffect::Answer(Answer::SignInOfferShown(
            wire::OfferRole::Receiver as i32
        ))]
    );
}

#[test]
fn repositories_pin_the_ticked_folders_and_the_ones_typed() {
    let mut scene = scenes::repositories();
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains("[ ] "), "one is unticked: {drawn}");
    assert!(drawn.contains("+   Add a repository…"), "{drawn}");
    for _ in 0..2 {
        press(&mut scene, KeyCode::Down);
    }
    press(&mut scene, KeyCode::Enter);
    for c in "/srv/typed".chars() {
        press(&mut scene, KeyCode::Char(c));
    }
    press(&mut scene, KeyCode::Enter);
    let effects = press(&mut scene, KeyCode::Enter);
    assert_eq!(
        effects,
        [SetupEffect::Pin {
            paths: vec![
                "/Users/jordan/src/amux".into(),
                "/Users/jordan/src/amuxcloud".into(),
                "/Users/jordan/notes".into(),
                "/srv/typed".into(),
            ],
            bring_in_recent_chats: true,
        }]
    );
    // A folder the daemon refuses keeps the screen, saying why.
    scene
        .onboarding
        .confirm_failed("/srv/typed does not exist".into());
    assert!(screen(&mut scene, 110, 34).contains("/srv/typed does not exist"));
    let fleet = scene.fleet.clone();
    let effects = scene.onboarding.confirmed(SetupStep::Repositories, &fleet);
    assert_eq!(effects, [SetupEffect::Home]);
}

/// The daemon counts recent chats by canonical path, so a folder typed any
/// other way is added under that one, and once.
#[test]
fn a_typed_folder_is_added_under_its_canonical_path() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("inside")).unwrap();
    let canonical = os::fs::canonical(dir.path()).unwrap();
    let canonical = canonical.to_str().unwrap();
    let mut scene =
        scenes::repositories_offered(vec![folder(canonical, wire::FolderKind::History)]);
    press(&mut scene, KeyCode::Char(' '));
    press(&mut scene, KeyCode::Down);
    press(&mut scene, KeyCode::Enter);
    let typed = dir.path().join("inside").join("..");
    for c in typed.to_str().unwrap().chars() {
        press(&mut scene, KeyCode::Char(c));
    }
    press(&mut scene, KeyCode::Enter);
    assert_eq!(
        press(&mut scene, KeyCode::Enter),
        [SetupEffect::Pin {
            paths: vec![canonical.into()],
            bring_in_recent_chats: false,
        }]
    );
}

/// The box counts the recent chats in the repositories ticked, as they are
/// ticked, and goes when those have none.
#[test]
fn repositories_offer_to_bring_in_the_recent_chats_they_have() {
    let mut scene = scenes::repositories();
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains("[x] Bring in 7 recent chats"), "{drawn}");
    // The folder the scene unticked, ticked again: capped at ten.
    press(&mut scene, KeyCode::Char(' '));
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains("Bring in 10 recent chats"), "{drawn}");
    for key in [KeyCode::Char(' '), KeyCode::Up, KeyCode::Char(' ')] {
        press(&mut scene, key);
    }
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains("Bring in 5 recent chats"), "{drawn}");
    // Unticked, they stay where they are.
    for _ in 0..4 {
        press(&mut scene, KeyCode::Down);
    }
    press(&mut scene, KeyCode::Char(' '));
    assert!(screen(&mut scene, 110, 34).contains("[ ] Bring in 5"));
    // Enter finishes from there too, leaving the box as it is.
    assert_eq!(
        press(&mut scene, KeyCode::Enter),
        [SetupEffect::Pin {
            paths: vec![
                "/Users/jordan/src/amux".into(),
                "/Users/jordan/notes".into()
            ],
            bring_in_recent_chats: false,
        }]
    );
    // None in what is kept: no box, nothing brought in.
    let mut scene =
        scenes::repositories_offered(vec![folder("/srv/ran", wire::FolderKind::History)]);
    assert!(!screen(&mut scene, 110, 34).contains("Bring in"));
    assert_eq!(
        press(&mut scene, KeyCode::Enter),
        [SetupEffect::Pin {
            paths: vec!["/srv/ran".into()],
            bring_in_recent_chats: false,
        }]
    );
}

fn folder(path: &str, kind: wire::FolderKind) -> wire::Folder {
    wire::Folder {
        path: path.to_owned(),
        name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        kind: kind as i32,
        ..Default::default()
    }
}

/// A folder already pinned is not asked about again, nor pinned twice.
#[test]
fn a_pinned_folder_is_not_asked_about_again() {
    let mut scene = scenes::repositories_offered(vec![
        folder("/srv/kept", wire::FolderKind::Pinned),
        folder("/srv/recent", wire::FolderKind::Recent),
        folder("/srv/ran", wire::FolderKind::History),
    ]);
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains("/srv/ran"), "{drawn}");
    assert!(
        !drawn.contains("/srv/kept") && !drawn.contains("/srv/recent"),
        "{drawn}"
    );
    let effects = press(&mut scene, KeyCode::Enter);
    assert_eq!(
        effects,
        [SetupEffect::Pin {
            paths: vec!["/srv/ran".into()],
            bring_in_recent_chats: false,
        }]
    );
}

/// Folders the desk finds after the step opened join it, ticked, and a
/// folder already listed keeps the person's tick: a first run's daemon
/// reads where Claude Code and Codex ran only once it has started.
#[test]
fn folders_found_after_the_step_opened_join_it() {
    let mut scene =
        scenes::repositories_offered(vec![folder("/srv/first", wire::FolderKind::History)]);
    // Unticked by the person.
    press(&mut scene, KeyCode::Char(' '));
    scenes::desk_offering(
        &mut scene.fleet,
        vec![
            folder("/srv/first", wire::FolderKind::History),
            folder("/srv/later", wire::FolderKind::History),
        ],
    );
    scene.onboarding.fleet_changed(&scene.fleet, NOW);
    let drawn = screen(&mut scene, 110, 34);
    assert!(drawn.contains("[ ] first         /srv/first"), "{drawn}");
    assert!(drawn.contains("[x] later         /srv/later"), "{drawn}");
}

/// The daemon offers up to fifty folders: a list longer than the window
/// shows the part around the focus and keeps what is under it in view.
#[test]
fn a_long_list_of_folders_scrolls_with_the_focus() {
    let folders = (0..50).map(|at| folder(&format!("/srv/r{at:02}"), wire::FolderKind::History));
    let mut scene = scenes::repositories_offered(folders.collect());
    let drawn = screen(&mut scene, 80, 24);
    assert!(drawn.contains("› [x] r00"), "{drawn}");
    assert!(drawn.contains("more"), "{drawn}");
    assert!(drawn.contains("Add a repository…"), "{drawn}");
    for at in 1..50 {
        press(&mut scene, KeyCode::Down);
        let drawn = screen(&mut scene, 80, 24);
        assert!(drawn.contains(&format!("› [x] r{at:02}")), "{drawn}");
        assert!(drawn.contains("+   Add a repository…"), "{drawn}");
    }
    press(&mut scene, KeyCode::Down);
    let drawn = screen(&mut scene, 80, 24);
    assert!(drawn.contains("› +   Add a repository…"), "{drawn}");
    assert!(drawn.contains("[x] r49"), "{drawn}");
}

#[test]
fn a_step_done_elsewhere_moves_the_screen_on() {
    let mut scene = scenes::sign_in();
    let fleet = scene.fleet.clone();
    let mut steps = scenes::steps([StepState::Needed; 6]);
    steps.steps[3].state = StepState::Done as i32;
    let effects = scene.onboarding.steps_changed(steps, &fleet);
    assert_eq!(effects, [shown(SetupStep::Repositories)]);
}

#[test]
fn finishing_walks_the_skipped_steps_too() {
    let fleet = scenes::fleet(true);
    let steps = scenes::steps([
        StepState::Done,
        StepState::Done,
        StepState::NotNeeded,
        StepState::Skipped,
        StepState::Skipped,
        StepState::Done,
    ]);
    let (mut onboarding, _) = Onboarding::open(
        SetupStep::SignIn,
        true,
        steps,
        scenes::settings(),
        "Mac",
        b"desk",
        false,
        &fleet,
    );
    let effects = onboarding.key(key(KeyCode::Esc), &fleet);
    assert_eq!(
        effects,
        [skip(SetupStep::SignIn), shown(SetupStep::Repositories)],
        "a skipped step is walked when finishing"
    );
    assert_eq!(
        onboarding.key(key(KeyCode::Esc), &fleet),
        [skip(SetupStep::Repositories), SetupEffect::Home]
    );
}

/// An experiment switched while the daemon runs reads as being applied,
/// not as on, until the restarted daemon runs it; then simply on. A switch
/// while it applies still asks for what the person pressed.
#[test]
fn an_experiment_being_applied_says_so_until_the_daemon_runs_it() {
    let mut scene = scenes::settings_applying();
    let drawn = settings_text(&mut scene.screen, 110, 40);
    let suspension = drawn
        .lines()
        .find(|line| line.contains("Suspension"))
        .unwrap_or_else(|| panic!("no Suspension row: {drawn}"));
    assert!(suspension.contains("applying…"), "{suspension}");
    assert!(
        drawn.contains("amux restarts to apply it. Agents keep running."),
        "{drawn}"
    );
    let workspaces = drawn
        .lines()
        .find(|line| line.contains("Workspaces"))
        .unwrap();
    assert!(workspaces.trim_end().ends_with("on"), "{workspaces}");

    // Pressed again before the restart: back to what runs.
    let focused = drawn
        .lines()
        .find(|line| line.contains('›'))
        .unwrap_or_default();
    assert!(focused.contains("Suspension"), "{focused}");
    assert_eq!(
        scene.screen.key(key(KeyCode::Enter)),
        [SettingsEffect::Update(Box::new(
            wire::UpdateSettingsRequest {
                experiments: Some(wire::ExperimentList {
                    names: vec!["workspaces".to_owned()],
                }),
                ..Default::default()
            }
        ))]
    );

    let mut applied = scene.screen.settings().clone();
    for experiment in &mut applied.experiments {
        experiment.applying = false;
    }
    scene.screen.settings_changed(applied);
    let drawn = settings_text(&mut scene.screen, 110, 40);
    let suspension = drawn
        .lines()
        .find(|line| line.contains("Suspension"))
        .unwrap();
    assert!(suspension.trim_end().ends_with("on"), "{suspension}");
    assert!(
        !drawn.contains("applying") && !drawn.contains("restarts"),
        "{drawn}"
    );
}

#[test]
fn every_setting_changes_at_once() {
    let mut page = scenes::settings_page(true).screen;
    let drawn = settings_text(&mut page, 110, 40);
    for words in [
        "This device's name",
        "desk",
        "Start amux when you log in",
        "Keep this Mac awake while it's plugged in",
        "+ Add a repository…",
        "Copy text when you select it",
        "Send usage counts",
        "Send reports automatically",
        "Signed in as jordan@example.com",
        "Pro",
        "Experiments",
        "Workspaces",
        "Suspension",
        "Suspend idle agents",
    ] {
        assert!(drawn.contains(words), "{words}: {drawn}");
    }
    assert!(!drawn.contains("applying"), "{drawn}");
    assert!(!drawn.contains("restarts"), "{drawn}");
    let update = |request: wire::UpdateSettingsRequest| SettingsEffect::Update(Box::new(request));
    page.key(key(KeyCode::Down));
    assert_eq!(
        page.key(key(KeyCode::Enter)),
        [update(wire::UpdateSettingsRequest {
            start_at_login: Some(false),
            ..Default::default()
        })]
    );
    page.key(key(KeyCode::Down));
    assert_eq!(
        page.key(key(KeyCode::Char(' '))),
        [update(wire::UpdateSettingsRequest {
            keep_awake: Some(false),
            ..Default::default()
        })]
    );
    // The first repository, removed.
    page.key(key(KeyCode::Down));
    assert_eq!(
        page.key(key(KeyCode::Char('x'))),
        [SettingsEffect::Pin {
            path: "/Users/jordan/src/amux".into(),
            pinned: false,
        }]
    );
    // A folder added to the list.
    page.key(key(KeyCode::Down));
    page.key(key(KeyCode::Down));
    page.key(key(KeyCode::Enter));
    for c in "/srv/new".chars() {
        page.key(key(KeyCode::Char(c)));
    }
    assert_eq!(
        page.key(key(KeyCode::Enter)),
        [SettingsEffect::Pin {
            path: "/srv/new".into(),
            pinned: true,
        }]
    );
    page.key(key(KeyCode::Down));
    assert!(matches!(
        page.key(key(KeyCode::Enter)).as_slice(),
        [SettingsEffect::CopyOnSelect(_)]
    ));
    // An experiment switched on beside the one on already, and the one on
    // switched off: the whole list goes each time.
    page.key(key(KeyCode::Char('G')));
    let experiments = |names: &[&str]| {
        update(wire::UpdateSettingsRequest {
            experiments: Some(wire::ExperimentList {
                names: names.iter().map(|name| (*name).to_owned()).collect(),
            }),
            ..Default::default()
        })
    };
    assert_eq!(
        page.key(key(KeyCode::Enter)),
        [experiments(&["workspaces", "suspension"])]
    );
    page.key(key(KeyCode::Up));
    assert_eq!(page.key(key(KeyCode::Enter)), [experiments(&[])]);
    page.key(key(KeyCode::Up));
    assert_eq!(page.key(key(KeyCode::Enter)), [SettingsEffect::SignOut]);
    // The name, renamed in its field.
    page.key(key(KeyCode::Char('g')));
    page.key(key(KeyCode::Enter));
    for _ in 0.."desk".len() {
        page.key(key(KeyCode::Backspace));
    }
    for c in "studio".chars() {
        page.key(key(KeyCode::Char(c)));
    }
    assert_eq!(
        page.key(key(KeyCode::Enter)),
        [update(wire::UpdateSettingsRequest {
            host_name: Some("studio".into()),
            ..Default::default()
        })]
    );
    assert_eq!(page.key(key(KeyCode::Esc)), [SettingsEffect::Close]);
}

/// Nightly builds send usage counts and reports: turning nightly on with
/// either off asks first and turns all three on together; while it is on,
/// both show locked on and don't change; turning it off leaves them on.
#[test]
fn nightly_builds_ask_before_turning_usage_counts_and_reports_on_and_lock_them() {
    let mut page = scenes::settings_page(true).screen;
    let mut settings = page.settings().clone();
    settings.telemetry = false;
    page.settings_changed(settings.clone());
    let update = |request: wire::UpdateSettingsRequest| SettingsEffect::Update(Box::new(request));
    let row = |page: &mut SettingsScreen, label: &str| {
        let drawn = settings_text(page, 110, 40);
        drawn
            .lines()
            .find(|line| line.contains(label))
            .unwrap()
            .to_owned()
    };
    // Telemetry, auto reports, nightly: the three rows above the account.
    page.key(key(KeyCode::Char('G')));
    for _ in 0..3 {
        page.key(key(KeyCode::Up));
    }
    assert!(row(&mut page, "Nightly builds").contains("› Nightly builds"));
    assert_eq!(page.key(key(KeyCode::Enter)), []);
    let drawn = settings_text(&mut page, 110, 40);
    assert!(drawn.contains("Turn on nightly builds?"), "{drawn}");
    assert!(
        drawn.contains("enter turn on") && drawn.contains("esc cancel"),
        "{drawn}"
    );
    // Cancelled, nothing changes and the screen stays.
    assert_eq!(page.key(key(KeyCode::Esc)), []);
    assert!(!settings_text(&mut page, 110, 40).contains("Turn on nightly builds?"));
    page.key(key(KeyCode::Enter));
    assert_eq!(
        page.key(key(KeyCode::Enter)),
        [update(wire::UpdateSettingsRequest {
            nightly: Some(true),
            telemetry: Some(true),
            auto_reports: Some(true),
            ..Default::default()
        })]
    );

    settings.telemetry = true;
    settings.nightly = true;
    page.settings_changed(settings.clone());
    for label in ["Send usage counts", "Send reports automatically"] {
        assert!(
            row(&mut page, label)
                .trim_end()
                .ends_with("on, for nightly"),
            "{label}"
        );
    }
    page.key(key(KeyCode::Up));
    assert_eq!(page.key(key(KeyCode::Enter)), [], "reports stay on");
    page.key(key(KeyCode::Up));
    assert_eq!(page.key(key(KeyCode::Enter)), [], "usage counts stay on");
    page.key(key(KeyCode::Down));
    page.key(key(KeyCode::Down));
    assert_eq!(
        page.key(key(KeyCode::Enter)),
        [update(wire::UpdateSettingsRequest {
            nightly: Some(false),
            ..Default::default()
        })]
    );

    // With both on already, nightly turns on without asking.
    settings.nightly = false;
    page.settings_changed(settings);
    assert_eq!(
        page.key(key(KeyCode::Enter)),
        [update(wire::UpdateSettingsRequest {
            nightly: Some(true),
            ..Default::default()
        })]
    );
}

#[test]
fn signed_out_the_settings_sign_in_in_the_browser_and_show_the_code() {
    let mut page = scenes::settings_page(false).screen;
    let drawn = settings_text(&mut page, 110, 40);
    assert!(drawn.contains("Not signed in"), "{drawn}");
    assert!(drawn.contains("enter sign in"), "{drawn}");
    assert_eq!(page.key(key(KeyCode::Enter)), [SettingsEffect::SignIn]);
    page.sign_in_code(
        wire::SignInCode {
            verification_uri_complete: "https://amux.sh/device?user_code=AB-CD".into(),
            user_code: "AB-CD".into(),
            ..Default::default()
        },
        true,
    );
    let drawn = settings_text(&mut page, 110, 40);
    assert!(drawn.contains("It should show AB-CD."), "{drawn}");
    assert!(!drawn.contains("did not open"), "{drawn}");
    // Leaving abandons the sign-in.
    assert_eq!(
        page.key(key(KeyCode::Esc)),
        [SettingsEffect::CancelSignIn, SettingsEffect::Close]
    );
}

#[test]
fn home_offers_to_finish_setting_up_and_takes_the_settings_key() {
    let mut home = new_home();
    let fleet = scenes::fleet(false);
    home.finish = 2;
    assert_eq!(
        home.key(&fleet, key(KeyCode::Char(','))),
        [FleetEffect::Settings]
    );
    home.key(&fleet, key(KeyCode::Down));
    assert_eq!(
        home.key(&fleet, key(KeyCode::Enter)),
        [FleetEffect::FinishSetup]
    );
    assert_eq!(
        home.key(&fleet, key(KeyCode::Char('x'))),
        [FleetEffect::DismissSetup]
    );
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| {
            home.draw(
                frame,
                frame.area(),
                &fleet,
                &HashMap::new(),
                None,
                0,
                theme(),
            )
        })
        .unwrap();
    let drawn = text(terminal.backend().buffer());
    assert!(drawn.contains("Finish setting up (2)"), "{drawn}");
    assert!(drawn.contains("enter finish   x dismiss"), "{drawn}");
}

/// With no folder chosen on its device, a new agent starts where one last
/// did there, and in a workspace of its own only inside a repository.
#[test]
fn a_new_agent_starts_where_one_last_did() {
    use crate::setup::{Item, OfferedFolder, Setup};
    let mut setup = Setup::defaults("/src/here", b"desk");
    let offered = [
        ("/src/app", true, None),
        ("/src/lib", true, Some(2)),
        ("/notes", false, Some(1)),
    ]
    .map(|(path, repository, last_used_ms)| OfferedFolder {
        path: path.to_owned(),
        last_used_ms,
        repository,
    });
    setup.take_folders(b"desk", &offered);
    assert!(setup.holds_folders(b"desk", &offered));
    assert_eq!(setup.folder, "/src/here", "where the client started");
    assert!(setup.offers(Item::Worktree), "not known to be outside one");

    setup.pick(Item::Host, "6c6170746f70");
    assert!(!setup.holds_folders(b"laptop", &offered));
    setup.take_folders(b"laptop", &offered);
    assert_eq!(setup.folder, "/src/lib");
    setup.pick(Item::Worktree, "");
    assert!(setup.worktree);
    setup.pick(Item::Folder, "/notes");
    assert!(!setup.offers(Item::Worktree));

    setup.folder.clear();
    let unused = offered.map(|folder| OfferedFolder {
        last_used_ms: None,
        ..folder
    });
    setup.take_folders(b"laptop", &unused);
    assert_eq!(setup.folder, "/src/app");
}

mod folder_panel {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ui_view::{FolderChoice, FolderChoices};

    use crate::setup::{FolderPick, FolderPicker};
    use crate::vocabulary::{typed_folders, used_folders};

    fn panel(choices: FolderChoices) -> FolderPicker {
        let mut panel = FolderPicker::new("studio".into());
        panel.take(choices);
        panel
    }

    fn taken(pick: FolderPick) -> FolderChoice {
        match pick {
            FolderPick::Take(folder) => folder,
            other => panic!("{other:?}"),
        }
    }

    /// Enter takes a folder used before; Ctrl+X takes it off the list, a
    /// repository the device keeps or one it remembers.
    #[test]
    fn a_folder_used_before_is_one_press() {
        let mut panel = panel(used_folders());
        let folder = taken(panel.key(KeyCode::Enter.into()));
        assert_eq!(folder.path, "/home/ana/src/amux");
        assert!(folder.in_repository);

        let ctrl_x = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL);
        for (folder, pinned) in [
            ("/home/ana/src/amux", true),
            ("/home/ana/src/infra", true),
            ("/home/ana/work/acme/website", false),
            ("/home/ana/notes", false),
        ] {
            assert!(panel.hints().contains(&("ctrl+x", "remove")));
            assert_eq!(
                panel.key(ctrl_x),
                FolderPick::Remove {
                    folder: folder.into(),
                    pinned
                }
            );
            panel.key(KeyCode::Down.into());
        }
        // The last row walks from home.
        assert_eq!(panel.key(ctrl_x), FolderPick::None);
        assert_eq!(panel.key(KeyCode::Enter.into()), FolderPick::None);
        assert_eq!(panel.asks(), ("", Some("~")));
    }

    /// Typing a path: Enter opens a plain folder by going on with the path,
    /// Tab completes any, and the folder typed can be used as it stands.
    #[test]
    fn a_path_is_completed_as_it_is_typed() {
        let mut panel = panel(used_folders());
        for c in "~/src/".chars() {
            panel.key(KeyCode::Char(c).into());
        }
        assert_eq!(panel.asks(), ("~/src/", None));
        panel.take(typed_folders());
        panel.key(KeyCode::Down.into());
        assert_eq!(panel.key(KeyCode::Enter.into()), FolderPick::None);
        assert_eq!(panel.asks(), ("~/src/experiments/", None));

        // An answer to words typed over is not taken.
        panel.take(typed_folders());
        for _ in 0.."experiments/".len() {
            panel.key(KeyCode::Backspace.into());
        }
        panel.take(typed_folders());
        panel.key(KeyCode::Tab.into());
        assert_eq!(panel.asks(), ("~/src/amux/", None));
        for _ in 0.."amux/".len() {
            panel.key(KeyCode::Backspace.into());
        }
        panel.take(typed_folders());
        for _ in 0..8 {
            panel.key(KeyCode::Down.into());
        }
        let folder = taken(panel.key(KeyCode::Enter.into()));
        assert_eq!(folder.path, "/home/ana/src");
        assert!(!folder.in_repository);
    }

    /// Folders arriving leave the pointer at the top until it is moved, and
    /// then on the folder it is on.
    #[test]
    fn the_pointer_stays_on_its_folder() {
        let mut panel = panel(FolderChoices::default());
        panel.take(used_folders());
        assert_eq!(
            taken(panel.key(KeyCode::Enter.into())).path,
            "/home/ana/src/amux"
        );
        panel.key(KeyCode::Down.into());
        let mut fewer = used_folders();
        fewer.folders.remove(0);
        panel.take(fewer);
        assert_eq!(
            taken(panel.key(KeyCode::Enter.into())).path,
            "/home/ana/src/infra"
        );
    }
}

#[test]
fn home_cards_try_it_from_the_phone_and_offer_the_trial() {
    let mut home = new_home();
    let fleet = scenes::fleet(false);
    home.cards = vec![
        ui_view::HomeCard::TryFromPhone {
            phone: "Ada's iPhone".into(),
        },
        ui_view::HomeCard::Trial { days: 7 },
    ];
    let mut terminal = Terminal::new(TestBackend::new(90, 24)).unwrap();
    let mut drawn = |home: &mut crate::home::Home| {
        terminal
            .draw(|frame| {
                home.draw(
                    frame,
                    frame.area(),
                    &fleet,
                    &HashMap::new(),
                    None,
                    0,
                    theme(),
                )
            })
            .unwrap();
        text(terminal.backend().buffer())
    };
    let text = drawn(&mut home);
    assert!(
        text.contains("Start one from Ada's iPhone: open amux there and tap +"),
        "{text}"
    );
    assert!(text.contains("Try Pro free for 7 days"), "{text}");
    // The phone card has nothing to open; it only goes away.
    home.key(&fleet, key(KeyCode::Down));
    assert_eq!(home.key(&fleet, key(KeyCode::Enter)), []);
    home.key(&fleet, key(KeyCode::Down));
    assert_eq!(
        home.key(&fleet, key(KeyCode::Enter)),
        [FleetEffect::OpenTrial]
    );
    assert_eq!(
        home.key(&fleet, key(KeyCode::Char('x'))),
        [FleetEffect::DismissCard(ui_view::HomeCard::Trial {
            days: 7
        })]
    );
    let text = drawn(&mut home);
    assert!(!text.contains("Try Pro free for 7 days"), "{text}");
    assert!(text.contains("Start one from Ada's iPhone"), "{text}");
}
