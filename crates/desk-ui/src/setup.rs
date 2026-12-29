//! Setting up, one step a screen in the whole window: the step's words and
//! choices on the left, with Not Now, where the run is and the step's own
//! press along the bottom, and on the right the drawing. Escape is Not Now
//! and Enter the step's press.

use std::time::Duration;

use app_core::accounts::{AccountView, SignInOfferView, SigningInView};
use app_core::devices::AskView;
use app_core::kit::KeysTarget;
use app_core::setup::{
    SetupAct, SetupAgentState, SetupPairing, SetupPairingWay, SetupReachable, SetupReadiness,
    SetupRepositories, SetupRepository, SetupScreen, SetupSignIn, SetupStepView, SetupView,
    SetupWelcome,
};
use app_core::{Act, FieldId, Offer as Offered, SetupOrder};
use app_desk::DeskScreen;
use gui::color::Shade;
use gui::el::{Align, El, Offer, column, layers, mark, maybe, nothing, row, scroll, space, words};
use gui::text::span;
use gui::window::Key;
use gui::window::accesskit::Role;
use wire::ByteKey;

use crate::controls::{Tone, button, dismiss, faded, spinner, typed_in};
use crate::devices::{Nearby, let_nearby_in};
use crate::does::{Do, Folders};
use crate::drawing::{Scene, dashes, drawing};
use crate::fields::line_field;
use crate::forms::{card, check_square, link, tick};
use crate::marks::provider_mark;
use crate::pairing::{asked_others, number, under_way, waits_for};
use crate::qr::qr;
use crate::sandboxes::can_run;
use crate::theme::*;
use crate::tile::tile;
use crate::words::fleet::folder;
use crate::words::{notices, offer};
use crate::{icons, middle};

/// The drawing's side of the window.
/// How long one step takes to give way to the next.
const FADE: Duration = Duration::from_millis(200);
const DRAWING: f32 = 420.0;
/// The widest the words of a step go.
const WORDS: f32 = 460.0;
const DOT: Duration = Duration::from_millis(300);
/// Where amux says what it sends.
const WHAT_AMUX_SENDS: &str = "https://amux.sh/docs/understand/what-amux-sends";

/// The step on show, which takes the window; nothing while setting up is
/// not.
pub fn setup(desk: &DeskScreen, mac: bool, nearby: Nearby) -> Option<El<Do>> {
    let setup = desk.pages.setup.as_ref()?;
    let step = setup.step.as_ref()?;
    Some(whole(desk, setup, step, mac, nearby))
}

fn whole(
    desk: &DeskScreen,
    setup: &SetupView,
    step: &SetupStepView,
    mac: bool,
    nearby: Nearby,
) -> El<Do> {
    let account = desk.pages.account.as_ref();
    let profile = &setup.profile;
    let shown = match &step.screen {
        SetupScreen::Welcome(it) => welcome(desk, it, profile, mac),
        SetupScreen::PairPhone(it) => pair_phone(it, step, account, mac),
        SetupScreen::KeepReachable(it) => keep_reachable(it, mac),
        SetupScreen::SignIn(it) => sign_in(it, step, account, mac),
        SetupScreen::Repositories(it) => repositories(it, profile),
    };
    let problem = maybe(step.problem.as_ref(), |it| {
        row([
            words(span(notices::not_taken(&it.why), SMALL, FAILURE))
                .selects()
                .grow(),
            dismiss(offer(&it.put_away)),
        ])
        .gap(8.0)
        .cross(Align::Start)
    });
    let nearby = match &step.screen {
        SetupScreen::PairPhone(_) => let_nearby_in(nearby),
        _ => nothing(),
    };
    let words = column([shown, nearby, problem])
        .gap(14.0)
        .pads([64.0, 44.0, 24.0, 44.0])
        .grow()
        .most_width(WORDS + 88.0);
    // Another step starts from its top, fading in as the last one fades.
    let words = scroll(("setup", step.part, step.step as u8), words).comes_and_goes(FADE);
    let left = column([layers([words]).grow_down(), buttons_bar(step, account)])
        .grow()
        .least(440.0, 0.0);
    let scene = Scene::of(step);
    row([
        left.moves_window(),
        column([]).width(1.0).fill(LINE),
        column([drawing(scene)])
            .width(DRAWING - 1.0)
            .pad_xy(8.0, 0.0)
            .fill(SIDEBAR)
            .moves_window()
            .stiff(),
    ])
    .cross(Align::Stretch)
    .fill(CONTENT)
}

/// Not Now, four dots for where the run is, and the step's press.
fn buttons_bar(step: &SetupStepView, account: Option<&AccountView>) -> El<Do> {
    let asked = matches!(
        &step.screen,
        SetupScreen::PairPhone(SetupPairing { ask: Some(ask), .. }) if !ask.waiting
    );
    let not_now = match asked {
        true => nothing(),
        false => {
            let later = button("Not now", Tone::Quiet, offer(&step.later));
            // In the help, Escape goes back to the code.
            match in_help(step) {
                true => later,
                false => later.key(Key::Escape),
            }
        }
    };
    let working = [&step.next, &step.later]
        .iter()
        .any(|offer| matches!(offer, Offered::Disabled(app_core::Why::Working)));
    let dots = row((0..4u8).map(|at| {
        let now = step.part.saturating_sub(1);
        let ink = match at.cmp(&now) {
            std::cmp::Ordering::Equal => TEXT,
            std::cmp::Ordering::Less => SECONDARY,
            std::cmp::Ordering::Greater => QUATERNARY,
        };
        column([])
            .id(("dot", at))
            .size(if at == now { 18.0 } else { 6.0 }, 6.0)
            .round(3.0)
            .fill(ink)
            .eases(DOT)
    }))
    .gap(6.0)
    .name(format!("Part {} of 4", step.part))
    .role(Role::ProgressIndicator);
    let presses = presses(step, account);
    let apart = if not_now.is_nothing() { 0.0 } else { 10.0 };
    let bar = row([
        not_now,
        column([dots]).pads([0.0, 0.0, 0.0, apart]),
        space(),
        maybe(working.then_some("Working"), spinner),
        row(presses).gap(8.0),
    ])
    .gap(8.0)
    .cross(Align::Middle)
    .height(59.0)
    .pad_xy(20.0, 0.0);
    column([column([]).height(1.0).fill(LINE), bar])
}

/// The pairing step shows its help in the code's place.
fn in_help(step: &SetupStepView) -> bool {
    matches!(
        &step.screen,
        SetupScreen::PairPhone(it) if it.way_round
            && it.ask.is_none()
            && !matches!(it.way, SetupPairingWay::ThroughAccount { .. })
    ) && step.paired.is_none()
}

/// What Enter does on the step, and what stands beside it.
fn presses(step: &SetupStepView, account: Option<&AccountView>) -> Vec<El<Do>> {
    let main = |name: &str, does: &Offered| {
        let shown = button(name, Tone::Primary, offer(does));
        shown.key(Key::Enter)
    };
    match &step.screen {
        SetupScreen::Welcome(_) => vec![main("Get Started", &step.next)],
        SetupScreen::KeepReachable(_) | SetupScreen::Repositories(_) => {
            vec![main("Continue", &step.next)]
        }
        SetupScreen::PairPhone(_) => Vec::new(),
        SetupScreen::SignIn(it) => {
            if let Some(signing) = account.and_then(|it| it.signing_in.as_ref()) {
                return vec![button("Cancel", Tone::Quiet, offer(&signing.cancel))];
            }
            match &it.offer {
                Some(SignInOfferView::Received {
                    accept, decline, ..
                }) => vec![
                    button("Use Another Account", Tone::Quiet, offer(decline)),
                    main("Continue", accept),
                ],
                Some(SignInOfferView::MayMake {
                    device_name, make, ..
                }) => vec![main(&format!("Sign In {device_name}"), make)],
                None => vec![main("Sign In…", &it.sign_in)],
            }
        }
    }
}

fn heading(title: impl Into<String>, sub: impl Into<String>) -> El<Do> {
    let sub: String = sub.into();
    column([
        words(span(title.into(), HEADING.weight(SEMIBOLD), TEXT)),
        maybe(Some(sub).filter(|sub| !sub.is_empty()), |sub| {
            words(span(sub, BODY, SECONDARY)).leading(3.0)
        }),
    ])
    .gap(8.0)
}

fn note(said: impl Into<String>) -> El<Do> {
    words(span(said.into(), SMALL, TERTIARY))
}

/// Choices on a card of their own.
fn choices<const N: usize>(rows: [El<Do>; N]) -> El<Do> {
    column(rows)
        .gap(12.0)
        .pads([14.0, 16.0, 14.0, 16.0])
        .fill(RAISED)
        .border(1.0, EDGE)
        .round(CARD_CORNER)
        .most_width(400.0)
}

fn line_under() -> El<Do> {
    column([]).height(1.0).fill(LINE)
}

fn here(mac: bool) -> &'static str {
    crate::words::here(mac)
}

fn welcome(desk: &DeskScreen, it: &SetupWelcome, profile: &ByteKey, mac: bool) -> El<Do> {
    let typed = {
        let profile = profile.clone();
        move |edit| Act::Setup(profile.clone(), SetupAct::NameTyped(edit))
    };
    let field = line_field(
        ("setup name", &profile.0),
        &it.name,
        BODY.weight(SEMIBOLD),
        typed,
    )
    .placeholder(format!("This {}", if mac { "Mac" } else { "PC" }))
    .on(Key::Escape, offer(&it.keep_name).ready().cloned());
    let at = KeysTarget::Field(FieldId::SetupName(profile.clone()));
    let field = field.el([]).name("The name your phone will see");
    let field = typed_in(field, at, desk.pages.keys.as_ref());
    let boxed = layers([field.level(Align::Middle)])
        .pad_xy(6.0, 0.0)
        .height(26.0)
        .focus_border(ACCENT.alpha(153, 153))
        .round(CONTROL);
    let name = row([
        middle(mark(icons::LAPTOP, 16.0, SECONDARY))
            .size(20.0, 20.0)
            .stiff(),
        column([
            boxed,
            column([words(span(
                "The name your phone will see",
                SMALL,
                SECONDARY,
            ))])
            .pads([0.0, 6.0, 0.0, 6.0]),
        ])
        .gap(1.0)
        .grow(),
    ])
    .gap(6.0)
    .cross(Align::Middle)
    .pads([7.0, 2.0, 7.0, 2.0]);
    let agents = it
        .agents
        .iter()
        .map(|agent| column([readiness(agent), line_under()]));
    let reports = tick(
        "Send a report automatically when something goes wrong",
        "",
        it.reports.on,
        offer(&it.reports.turn),
    );
    let counts = row([
        words(span(
            "amux counts how it’s used, never what you write.",
            SMALL,
            TERTIARY,
        )),
        link(
            "What amux sends",
            SMALL,
            Offer::Ready(Do::Open(WHAT_AMUX_SENDS.to_owned())),
        ),
    ])
    .gap(4.0)
    .pads([0.0, 0.0, 0.0, 24.0]);
    let sub = format!(
        "Agents run on {}. Follow them, answer them and start new ones from your phone.",
        here(mac)
    );
    column([
        heading("Welcome to amux", sub),
        column([line_under(), name, line_under()].into_iter().chain(agents))
            .pads([24.0, 0.0, 0.0, 0.0]),
        column([reports, counts])
            .gap(6.0)
            .pads([20.0, 0.0, 0.0, 0.0]),
    ])
}

/// Whether an agent can start here with one of the programs.
fn readiness(agent: &SetupReadiness) -> El<Do> {
    let installed = !matches!(agent.state, SetupAgentState::NotInstalled { .. });
    let detail = match (installed, &*agent.version) {
        (false, _) => "Optional".to_owned(),
        (true, "") => "Installed".to_owned(),
        (true, version) => version.to_owned(),
    };
    let meta = |said: &str, ink| words(span(said.to_owned(), SMALL, ink)).lines(1);
    let state = match &agent.state {
        SetupAgentState::NotInstalled { url } => {
            let install = match url.is_empty() {
                true => nothing(),
                false => row([
                    meta(" · ", TERTIARY),
                    link("Install…", SMALL, Offer::Ready(Do::Open(url.clone()))),
                ]),
            };
            row([meta("Not installed", TERTIARY), install])
        }
        SetupAgentState::SignedOut { .. } => row([meta("Not signed in", CAUTION)]),
        SetupAgentState::SignedIn => row([
            mark(icons::CHECK, 12.0, SECONDARY),
            meta("Signed in", SECONDARY),
        ])
        .gap(5.0),
        SetupAgentState::Checking => row([meta("Checking…", TERTIARY)]),
    };
    let shown = provider_mark(&agent.provider, 18.0, SECONDARY);
    let shown = shown.unwrap_or_else(|| mark(icons::AGENT, 18.0, SECONDARY));
    let sign_in = match &agent.state {
        SetupAgentState::SignedOut { hint } => Some(sign_in_steps(hint)),
        _ => None,
    };
    let sign_in = maybe(sign_in, |said| words(span(said, SMALL, SECONDARY)));
    row([
        middle(shown)
            .size(20.0, 20.0)
            .fade(if installed { 1.0 } else { 0.72 })
            .stiff(),
        column([
            words(span(agent.name.clone(), BODY, TEXT)).lines(1),
            meta(&detail, SECONDARY),
            sign_in,
        ])
        .gap(1.0)
        .grow(),
        state.stiff(),
    ])
    .gap(12.0)
    .cross(Align::Middle)
    .pads([11.0, 2.0, 11.0, 2.0])
    .id(&agent.provider)
}

/// How to sign an agent in, from its program's own words.
fn sign_in_steps(hint: &str) -> String {
    match hint.trim().trim_end_matches('.') {
        "" => "Sign it in from a terminal.".to_owned(),
        steps => format!("{steps} in a terminal."),
    }
}

fn pair_phone(
    it: &SetupPairing,
    step: &SetupStepView,
    account: Option<&AccountView>,
    mac: bool,
) -> El<Do> {
    let shown = if let Some(paired) = &step.paired {
        heading(
            format!("Paired with {paired}"),
            "Your agents are on your phone now.",
        )
    } else if let Some(ask) = &it.ask {
        asked(ask)
    } else {
        match &it.way {
            SetupPairingWay::ThroughAccount { free } => through_account(it, account, *free, mac),
            SetupPairingWay::Code => code_section(it, false, mac),
            SetupPairingWay::AccountPutOff => code_section(it, true, mac),
        }
    };
    let other = maybe(it.other_paired.as_ref(), |other| {
        note(format!(
            "{other} paired with {} too. Your phone pairs the same way.",
            here(mac)
        ))
    });
    column([shown, other]).gap(14.0)
}

/// The room around a code, inside its card.
const CODE_EDGE: f32 = 12.0;

/// The code a phone scans, `side` wide with its card, and what to do with it
/// beside it.
fn code_row(it: &SetupPairing, side: f32, detail: &str) -> El<Do> {
    let side = side - 2.0 * CODE_EDGE;
    let code = match &it.code {
        Some(code) => qr(code, side),
        None => middle(spinner("Making a code")).size(side, side),
    };
    let code = layers([code.name("Code for a phone to scan")])
        .pad(CODE_EDGE)
        .fill(PAPER)
        .border(1.0, LINE)
        .round(CARD_CORNER);
    // Once a phone has scanned it the whole card is done with.
    let code = match &it.joining {
        Some(_) => layers([code.fade(0.3), middle(spinner("Pairing"))]),
        None => code,
    }
    .stiff();
    let said = match &it.joining {
        Some(joining) => column([under_way(format!("{joining} is pairing"))]),
        None => column([
            words(span(
                "Scan with the phone’s camera",
                ROW.weight(MEDIUM),
                TEXT,
            )),
            words(span(detail.to_owned(), BODY, SECONDARY)),
        ])
        .gap(4.0),
    };
    row([code, said.most_width(260.0).grow()])
        .gap(24.0)
        .cross(Align::Middle)
}

/// A camera reads black on white, whatever the window's colours.
const PAPER: Shade = Shade::hex(0xFFFFFF, 0xFFFFFF);

fn code_section(it: &SetupPairing, put_off: bool, mac: bool) -> El<Do> {
    let sub = match put_off {
        true => format!(
            "Without an account, your phone pairs on the same network as {}.",
            here(mac)
        ),
        false => "Answer and start agents from your iPhone or Android phone.".to_owned(),
    };
    let top = heading("Connect your phone", sub);
    if it.way_round {
        return column([top, help_card(it, mac)]).gap(20.0);
    }
    let code = code_row(
        it,
        150.0,
        "A phone without amux is shown where to get it. Then scan again, or press Pair in the app.",
    );
    let toggle = offer(&it.show_way_round);
    let help = link(&format!("Phone can’t find {}?", here(mac)), SMALL, toggle);
    column([top, column([code]).pads([4.0, 0.0, 0.0, 0.0]), help]).gap(18.0)
}

/// What usually keeps a phone from finding this computer.
fn help_card(it: &SetupPairing, mac: bool) -> El<Do> {
    let bullet = |said: &str| {
        row([
            words(span("•", BODY, SECONDARY)).stiff(),
            words(span(said.to_owned(), BODY, SECONDARY)).grow(),
        ])
        .gap(8.0)
        .cross(Align::Start)
    };
    let firewall =
        (!mac).then(|| bullet("Windows Firewall may be blocking amux: allow it on this step."));
    let through = offer(&it.through_account);
    let through_shown = !matches!(through, Offer::Hidden);
    let pro = through_shown.then_some(
        "Or pair through your amux account, from any network: sign in here and on your phone. \
         That needs Pro.",
    );
    column([
        words(span(
            format!(
                "Your phone needs to reach {} on the same network.",
                here(mac)
            ),
            BODY.weight(MEDIUM),
            TEXT,
        )),
        column(
            [
                bullet(
                    "Is it on the same Wi-Fi? Guest and office networks often keep devices apart.",
                ),
                bullet("A VPN on either device can hide it."),
            ]
            .into_iter()
            .chain(firewall)
            .collect::<Vec<_>>(),
        )
        .gap(4.0),
        maybe(pro, |pro| words(span(pro, BODY, SECONDARY))),
        // The way back is first, where the link into the help was, so a
        // second click of a double click cannot start pairing by account.
        row([
            button(
                "Show the Code Again",
                Tone::Quiet,
                offer(&it.show_way_round),
            )
            .key(Key::Escape),
            button("Pair Through My Account", Tone::Primary, through),
        ])
        .gap(8.0)
        .pads([4.0, 0.0, 0.0, 0.0]),
    ])
    .gap(10.0)
    .pad(16.0)
    .fill(RAISED)
    .border(1.0, EDGE)
    .round(CARD_CORNER)
    .most_width(440.0)
}

fn through_account(
    it: &SetupPairing,
    account: Option<&AccountView>,
    free: bool,
    mac: bool,
) -> El<Do> {
    let email = account.map_or("", |it| &*it.account.email);
    let sign_in = match email {
        "" => "sign in to the same account".to_owned(),
        email => format!("sign in as {email}"),
    };
    let computer = match &*it.computer {
        "" => here(mac),
        name => name,
    };
    let top = heading(
        "Pair through your account",
        format!(
            "On your phone, open amux and {sign_in}. Press Pair beside {computer} under Devices, \
             and both show a number to compare."
        ),
    );
    let relay = format!(
        "From another network, your phone reaches {} through amux’s relay, encrypted end to end.{}",
        here(mac),
        if free {
            " Your plan doesn’t include that: it needs Pro."
        } else {
            ""
        }
    );
    let code = maybe(it.code.as_ref(), |_| {
        code_row(it, 104.0, "That works on the same Tailscale network.")
    });
    column([
        top,
        under_way("Waiting for your phone".to_owned()),
        code,
        note(relay),
    ])
    .gap(18.0)
}

/// A phone that asked from its app: the number both show, to answer here.
fn asked(ask: &AskView) -> El<Do> {
    let name = crate::words::device(&ask.name);
    let answers = match ask.waiting {
        true => waits_for(name),
        false => column([
            asked_others(&ask.others),
            row([
                button("They Match", Tone::Primary, offer(&ask.yes)),
                button("Not Now", Tone::Quiet, offer(&ask.no)).key(Key::Escape),
            ])
            .gap(8.0),
        ])
        .gap(18.0),
    };
    column([
        words(span(
            format!("{name} wants to pair"),
            DISPLAY.weight(SEMIBOLD),
            TEXT,
        )),
        number(&ask.number, NUMBER),
        words(span(
            format!("Does {name} show the same number? Confirm on both."),
            READING,
            SECONDARY,
        )),
        answers,
    ])
    .gap(18.0)
}

fn keep_reachable(it: &SetupReachable, mac: bool) -> El<Do> {
    let computer = match &*it.computer {
        "" => here(mac),
        name => name,
    };
    let start = maybe(it.start_at_login.as_ref(), |start| {
        tick(
            "Start amux when you log in",
            "",
            start.on,
            offer(&start.turn),
        )
    });
    let awake = tick(
        &format!(
            "Keep {} awake while it’s plugged in",
            if mac { "this Mac" } else { "this PC" }
        ),
        "On battery, only while an agent is working.",
        it.keep_awake.on,
        offer(&it.keep_awake.turn),
    );
    column([
        heading(
            format!("Keep {computer} ready"),
            "So your phone can reach it whenever you need it.",
        ),
        choices([start, awake]),
    ])
    .gap(18.0)
}

fn sign_in(
    it: &SetupSignIn,
    step: &SetupStepView,
    account: Option<&AccountView>,
    mac: bool,
) -> El<Do> {
    match &it.offer {
        Some(SignInOfferView::MayMake {
            device_name, email, ..
        }) => {
            let account = match &**email {
                "" => format!("Sign {device_name} in to {}’s account", here(mac)),
                email => format!("Sign {device_name} in as {email}"),
            };
            column([
                heading(
                    format!("Sign in {device_name} too"),
                    format!(
                        "{account}, so with Pro it can reach {} from any network.",
                        here(mac)
                    ),
                ),
                note("Your phone will ask you to confirm."),
            ])
            .gap(12.0)
        }
        Some(SignInOfferView::Received {
            device_name,
            email,
            account_name,
            failed,
            accept,
            ..
        }) => {
            let shown: &str = match &**email {
                "" => account_name,
                email => email,
            };
            let card = row([
                crate::tile::face(shown, None, 28.0),
                column([
                    words(span(shown.to_owned(), BODY, TEXT)).lines(1),
                    words(span(format!("Offered by {device_name}"), SMALL, SECONDARY)).lines(1),
                ])
                .gap(1.0)
                .grow(),
            ])
            .gap(12.0)
            .cross(Align::Middle)
            .pad(14.0)
            .fill(RAISED)
            .border(1.0, EDGE)
            .round(CARD_CORNER)
            .most_width(400.0);
            let working = matches!(accept, Offered::Disabled(app_core::Why::Working));
            let after = match (working, failed) {
                (true, _) => under_way("Signing in…".to_owned()),
                (false, Some(failed)) => words(span(
                    notices::offer_failure(failed, device_name),
                    SMALL,
                    FAILURE,
                )),
                (false, None) => nothing(),
            };
            column([
                heading(
                    "Reach it from anywhere",
                    format!(
                        "You’re signed in to amux on {device_name}. Use the same account here, \
                         and with Pro your phone can reach {} on any network.",
                        here(mac)
                    ),
                ),
                column([card, after]).gap(12.0),
            ])
            .gap(20.0)
        }
        None => sign_in_here(it, step, account),
    }
}

fn sign_in_here(it: &SetupSignIn, step: &SetupStepView, account: Option<&AccountView>) -> El<Do> {
    let through = matches!(step.order, SetupOrder::AccountFirst { .. });
    let title = match through {
        true => "Sign in to pair from anywhere",
        false => "Reach it from anywhere",
    };
    let sub = match through {
        true => "Sign in here and on your phone, and they can find each other on any network. \
                 That needs Pro."
            .to_owned(),
        false => format!(
            "Optional. {} connects on this network without an account. With Pro, signing in lets \
             it connect from anywhere else too, through amux’s relay.",
            step.paired.as_deref().unwrap_or("Your phone")
        ),
    };
    let top = heading(title, sub);
    if let Some(signing) = account.and_then(|it| it.signing_in.as_ref()) {
        return column([top, signing_in(signing)]).gap(20.0);
    }
    let below = match &it.also {
        Some(also) => choices([tick(
            &format!("Also sign in {}", also.name),
            "Your phone asks you to confirm. No second trip through the browser.",
            also.tick.on,
            offer(&also.tick.turn),
        )]),
        None => note("Signing in opens your browser."),
    };
    let relay = note("The relay carries encrypted traffic. It can’t read your chats or code.");
    column([top, column([below, relay]).gap(12.0)]).gap(20.0)
}

/// A sign-in under way in the browser: the code to check there.
fn signing_in(signing: &SigningInView) -> El<Do> {
    let code = signing.code.as_ref().filter(|code| !code.code.is_empty());
    let code = maybe(code, |code| {
        words(span(
            code.code.clone(),
            CODE.weight(SEMIBOLD).sized(17.0),
            TEXT,
        ))
        .selects()
        .side(Align::Middle)
    });
    let card = column([
        words(span(
            "Continue in your browser. Check the code matches:",
            SMALL,
            SECONDARY,
        ))
        .lines_stand(Align::Middle),
        code,
    ])
    .gap(10.0)
    .pads([18.0, 20.0, 18.0, 20.0])
    .fill(RAISED)
    .border(1.0, EDGE)
    .round(CARD_CORNER);
    column([
        card,
        column([under_way("Waiting for the browser…".to_owned())]).side(Align::Middle),
    ])
    .gap(14.0)
    .most_width(400.0)
}

fn repositories(it: &SetupRepositories, profile: &ByteKey) -> El<Do> {
    let count = it.rows.len();
    let rows: Vec<_> = it
        .rows
        .iter()
        .enumerate()
        .map(|(at, row)| repository(row, at + 1 < count))
        .collect();
    let rows = match rows.is_empty() {
        true => vec![
            column([words(span(
                "Nothing yet. Drop a folder below.",
                BODY,
                SECONDARY,
            ))])
            .pad(14.0),
        ],
        false => rows,
    };
    let list = layers([scroll("setup folders", column(rows)).most_height(200.0)])
        .fill(RAISED)
        .border(1.0, EDGE)
        .round(CARD_CORNER)
        .clip()
        .most_width(440.0);
    let folders = Folders::Setup(profile.clone());
    let dropped = folders.clone();
    let drop = row([
        mark(icons::FOLDER, 14.0, SECONDARY),
        words(span("Drop folders here, or", SMALL, SECONDARY)),
        link("Choose…", SMALL, Offer::Ready(Do::PickFolders(folders))),
    ])
    .gap(8.0)
    .cross(Align::Middle)
    .side(Align::Middle);
    let target = layers([
        // Under the words, or it takes the presses meant for them.
        dashes(QUATERNARY, CARD_CORNER, 1.5, [5.0, 4.0]),
        column([drop]).pad_xy(0.0, 11.0),
        column([]).fill(HOVER).round(CARD_CORNER).on_drag(),
    ])
    .round(CARD_CORNER)
    .most_width(440.0)
    .drops_folders(move |clip| Do::DroppedFolders(dropped.clone(), clip.files));
    let bring_in = maybe(it.bring_in.as_ref(), |bring| {
        let title = match it.recent_chats {
            1 => "Bring in 1 recent chat".to_owned(),
            count => format!("Bring in {count} recent chats"),
        };
        tick(
            &title,
            "From your agents in these repositories, over the last 30 days. Write to one to \
             continue a copy here or on your phone.",
            bring.on,
            offer(&bring.turn),
        )
    });
    column([
        heading(
            "Where should agents work?",
            match it.ran {
                true => "Where your agents ran lately. New agents offer these first.",
                false => "New agents offer these folders first.",
            },
        ),
        column([list, target]).gap(10.0).pads([18.0, 0.0, 0.0, 0.0]),
        column([bring_in]).pads([16.0, 0.0, 0.0, 0.0]),
        maybe(it.sandboxes.as_ref(), |can| {
            column([card([can_run(can)]).most_width(440.0)]).pads([16.0, 0.0, 0.0, 0.0])
        }),
    ])
}

/// A folder agents have worked in, and whether new ones are offered it.
fn repository(it: &SetupRepository, ruled: bool) -> El<Do> {
    let (parent, name) = match it.path.rsplit_once(['/', '\\']) {
        Some((parent, name)) => (folder(parent), name.to_owned()),
        None => (String::new(), it.path.clone()),
    };
    let does = offer(&it.tick.turn);
    let fade = faded(&does);
    let shown = row([
        tile(it.mark.as_ref(), false, 22.0),
        column([
            words(span(name.clone(), BODY, TEXT)).lines(1),
            words(span(parent, SMALL, SECONDARY)).cut_start(),
        ])
        .gap(1.0)
        .grow(),
        check_square(it.tick.on),
    ])
    .gap(10.0)
    .cross(Align::Middle)
    .pads([8.0, 14.0, 8.0, 14.0])
    .fade(fade)
    .name(name)
    .help(it.path.clone())
    .role(Role::CheckBox)
    .on(it.tick.on)
    .press(does);
    // The line lies over the row's foot, adding nothing to its height.
    let under = match ruled {
        true => column([line_under()]).level(Align::End),
        false => nothing(),
    };
    layers([shown, under]).id(&it.path)
}
