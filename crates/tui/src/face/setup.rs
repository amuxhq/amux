//! Setting up, the first time amux runs on a machine: the step on show,
//! which takes the window over home, as the core puts it. The arrows walk
//! what can be pressed and ticked; Enter goes on and Esc puts the step off,
//! which are the core's.

use app_core::accounts::{AccountView, SignInOfferView};
use app_core::setup::{
    SetupAgentState, SetupPairing, SetupPairingWay, SetupReachable, SetupRepositories, SetupScreen,
    SetupSignIn, SetupStepView, SetupTick, SetupWelcome,
};
use app_core::{FieldId, Offer, SetupOrder};
use app_term::TermIntent;
use wire::ByteKey;

use super::Fields;
use super::doc::{Doc, MARGIN};
use super::words::not_taken;

const SAFE: &str = "The relay carries encrypted traffic. It can’t read your chats or code.";

/// Whether the step is showing an ask waiting for an answer (a pairing
/// request, a sign-in offer, or a problem), so Enter should answer it
/// rather than going on.
pub(super) fn asking(step: &SetupStepView) -> bool {
    step.problem.is_some()
        || matches!(
            &step.screen,
            SetupScreen::PairPhone(pairing) if pairing.ask.is_some()
        )
        || matches!(
            &step.screen,
            SetupScreen::SignIn(sign_in) if sign_in.offer.is_some()
        )
}

pub(super) fn draw(
    doc: &mut Doc,
    profile: &ByteKey,
    step: &SetupStepView,
    account: Option<&AccountView>,
    fields: &Fields<'_>,
    rows: usize,
) {
    let theme = doc.theme;
    doc.blank();
    steps(doc, step);
    doc.blank();
    match &step.screen {
        SetupScreen::Welcome(welcome) => {
            let next = step.next.ready().map(|act| TermIntent::Act(act.clone()));
            self::welcome(doc, profile, welcome, fields, next);
        }
        SetupScreen::PairPhone(pairing) => self::pairing(doc, pairing, rows),
        SetupScreen::KeepReachable(reachable) => keep(doc, step.paired.as_deref(), reachable),
        SetupScreen::SignIn(sign_in) => self::sign_in(doc, step, sign_in, account, rows),
        SetupScreen::Repositories(repositories) => self::repositories(doc, repositories),
    }
    if let Some(problem) = &step.problem {
        doc.blank();
        doc.para(&not_taken(&problem.why), MARGIN, theme.warning());
        doc.line().offer("ok", &problem.put_away);
    }
    // Continuing and putting it off are Enter and Esc, said in the keys row.
}

/// `amux` and the four parts by name: the one on screen dotted, those
/// before it ticked.
fn steps(doc: &mut Doc, step: &SetupStepView) {
    let theme = doc.theme;
    let (second, third) = match step.order {
        SetupOrder::PhoneFirst => ("Phone", "Account"),
        SetupOrder::AccountFirst { .. } => ("Account", "Phone"),
    };
    let parts = ["Welcome", second, third, "Repositories"];
    doc.line()
        .put("amux", theme.emphasis())
        .put("   ", theme.faint());
    let now = usize::from(step.part);
    for (at, name) in parts.into_iter().enumerate() {
        let (mark, mark_ink, ink) = match (at + 1).cmp(&now) {
            std::cmp::Ordering::Equal => ("● ", theme.attention(), theme.emphasis()),
            std::cmp::Ordering::Less => ("✓ ", theme.ok(), theme.muted()),
            std::cmp::Ordering::Greater => ("○ ", theme.faint(), theme.faint()),
        };
        if at > 0 {
            doc.put("   ", theme.faint());
        }
        doc.put(mark, mark_ink).put(name, ink);
    }
}

fn title(doc: &mut Doc, title: &str, why: &str) {
    let theme = doc.theme;
    doc.line().put(title, theme.emphasis());
    if !why.is_empty() {
        doc.para(why, MARGIN, theme.muted());
    }
    doc.blank();
}

/// A box to tick: `[x] words`, with what more there is to say under it.
fn tick(doc: &mut Doc, tick: &SetupTick, words: &str, detail: &str) {
    let theme = doc.theme;
    let mark = if tick.on { "[x] " } else { "[ ] " };
    doc.line();
    match &tick.turn {
        Offer::Ready(act) => {
            doc.press(
                &format!("{mark}{words}"),
                theme.text(),
                TermIntent::Act(act.clone()),
            );
        }
        _ => {
            doc.put(format!("{mark}{words}"), theme.faint());
        }
    }
    if !detail.is_empty() {
        doc.para(detail, MARGIN + 4, theme.muted());
    }
}

fn welcome(
    doc: &mut Doc,
    profile: &ByteKey,
    welcome: &SetupWelcome,
    fields: &Fields<'_>,
    next: Option<TermIntent>,
) {
    let theme = doc.theme;
    title(
        doc,
        "Welcome to amux",
        "Agents run on this computer. Follow them, answer them and start new ones from your phone.",
    );
    doc.heading("This computer");
    doc.line().put("Name", theme.muted()).pad_to(MARGIN + 10);
    fields.put(doc, FieldId::SetupName(profile.clone()), "", next);
    doc.line()
        .pad_to(MARGIN + 10)
        .put("as your phone will see it  ", theme.faint());
    doc.offer("keep the old name", &welcome.keep_name);
    doc.blank();
    doc.heading("Agents");
    for agent in &welcome.agents {
        let number = if agent.version.is_empty() {
            "—"
        } else {
            &agent.version
        };
        doc.line()
            .put(&agent.name, theme.text())
            .pad_to(MARGIN + 14)
            .put(number, theme.faint())
            .pad_to(MARGIN + 28);
        let (mark, mark_ink, words, then) = match &agent.state {
            SetupAgentState::SignedIn => ("✓ ", theme.ok(), "signed in", ""),
            SetupAgentState::Checking => ("○ ", theme.faint(), "checking…", ""),
            SetupAgentState::SignedOut { hint } => {
                ("○ ", theme.warning(), "not signed in", hint.as_str())
            }
            SetupAgentState::NotInstalled { url } => {
                ("○ ", theme.faint(), "not installed", url.as_str())
            }
        };
        doc.put(mark, mark_ink).put(words, theme.muted());
        if !then.is_empty() {
            doc.put(format!("   {then}"), theme.faint());
        }
    }
    // Only once every check is in: an agent still being checked may be
    // ready.
    let ready = welcome.agents.iter().any(|agent| {
        matches!(
            agent.state,
            SetupAgentState::SignedIn | SetupAgentState::Checking
        )
    });
    if !ready {
        doc.para(
            "Install and sign in to one of them, then come back; this list updates by itself.",
            MARGIN,
            theme.muted(),
        );
    }
    doc.blank();
    doc.heading("Privacy");
    self::tick(
        doc,
        &welcome.reports,
        "Send a report automatically when something goes wrong",
        "It never includes your chats, code or file names.",
    );
    doc.blank();
    doc.para(
        "amux counts how it’s used, never what you write. Settings turns it off.",
        MARGIN,
        theme.faint(),
    );
}

/// Columns between a QR code and the words beside it.
const GAP: usize = 4;
/// The narrowest the words beside a code are worth drawing.
const TEXT_LEAST: usize = 34;
/// The rows drawn under a code: the step's own offers, and the blank
/// above them.
const UNDER: usize = 2;

/// A QR code with words to its right, when the window has room for both;
/// false, with nothing drawn, when it has not.
fn beside(doc: &mut Doc, link: &str, rows: usize, words: impl Fn(&mut Doc)) -> bool {
    let Some(code) = crate::qr::Code::encode(link) else {
        return false;
    };
    let (columns, height) = code.cells();
    let room = doc.width.saturating_sub(2 * MARGIN);
    let left = rows.saturating_sub(doc.lines.len() + UNDER);
    if room < columns + GAP + TEXT_LEAST || left < height {
        return false;
    }
    let theme = doc.theme;
    let mut side = Doc::new(room - columns - GAP + 2 * MARGIN, theme);
    words(&mut side);
    let dark = crate::theme::luminance(theme.tokens.background.rgb) < 0.18;
    doc.beside(code.lines(dark, theme.text()), side, MARGIN + columns + GAP);
    true
}

/// How large the window has to be for the code of `link` to show beside
/// its words.
fn room_for(doc: &mut Doc, link: &str, what: &str) {
    let Some(code) = crate::qr::Code::encode(link) else {
        return;
    };
    let (columns, height) = code.cells();
    let columns = columns + GAP + TEXT_LEAST + 2 * MARGIN;
    // The steps' names, the title and its sentence, their gaps and the
    // keys.
    let rows = height + 10;
    let theme = doc.theme;
    doc.para(
        &format!("Make this window at least {columns} columns wide and {rows} rows tall {what}."),
        MARGIN,
        theme.muted(),
    );
}

/// The page a pairing link opens, with no code in it: scanning it only
/// gets the app, which then asks.
fn page_of(link: &str) -> Option<&str> {
    link.split_once('#').map(|(page, _)| page)
}

fn pairing(doc: &mut Doc, pairing: &SetupPairing, rows: usize) {
    let theme = doc.theme;
    if let Some(ask) = &pairing.ask {
        title(
            doc,
            &format!("{} wants to pair", ask.name),
            "Does your phone show the same number? Confirm on both.",
        );
        super::devices::ask_number(doc, ask);
        return;
    }
    match pairing.way {
        SetupPairingWay::ThroughAccount { free } => {
            let sub = match free {
                false => "You’re signed in to amux.",
                true => "You’re on the free plan, so amux’s relay can’t connect your phone yet.",
            };
            title(doc, "Connect your phone", sub);
            if free {
                doc.para(
                    "On this network, press Pair on this computer under Devices. From anywhere else, get Pro at amux.sh/offer first.",
                    MARGIN,
                    theme.text(),
                );
            } else {
                for (at, words) in [
                    "Open amux on your phone, signed in to the same account",
                    "Under Devices, press Pair on this computer",
                    "Compare the number both show",
                ]
                .into_iter()
                .enumerate()
                {
                    doc.line()
                        .put(format!("{}  ", at + 1), theme.faint())
                        .put(words, theme.text());
                }
            }
            doc.blank();
            doc.para(
                "No amux on your phone yet? It’s in the App Store and on Google Play.",
                MARGIN,
                theme.faint(),
            );
        }
        SetupPairingWay::Code | SetupPairingWay::AccountPutOff => {
            title(
                doc,
                "Connect your phone",
                "Pair once, and only your own phone: it can run agents on this computer as you.",
            );
            // What it waits for, what usually keeps a phone from finding
            // this computer, and the ways round: beside the code where it
            // shows, so the code has the rows it needs.
            let waiting = |side: &mut Doc| {
                let theme = side.theme;
                if let Some(joining) = &pairing.joining {
                    side.para(&format!("{joining} is pairing…"), MARGIN, theme.muted());
                } else if pairing.code.is_some() {
                    side.para("Waiting for your phone…", MARGIN, theme.faint());
                }
                if pairing.way_round {
                    side.blank();
                    side.line()
                        .put("Phone can’t find this computer?", theme.emphasis());
                    side.para(
                        "They need to be on the same network. Guest or office Wi-Fi, or a VPN, can keep them apart.",
                        MARGIN,
                        theme.muted(),
                    );
                    side.para(
                        "Or pair through your account, from any network. That needs Pro.",
                        MARGIN,
                        theme.muted(),
                    );
                }
                side.blank();
                side.line();
                side.offer("pair through my account", &pairing.through_account);
                let way_round = match pairing.way_round {
                    true => "hide this",
                    false => "phone can’t find it?",
                };
                side.offer(way_round, &pairing.show_way_round);
            };
            let asks = |side: &mut Doc| {
                let theme = side.theme;
                side.blank();
                side.line().put("Pair from the app", theme.emphasis());
                side.para(
                    "Open it and press Pair next to this computer.",
                    MARGIN,
                    theme.muted(),
                );
                side.blank();
                waiting(side);
            };
            match &pairing.code {
                Some(link) => {
                    let whole = |side: &mut Doc| {
                        let theme = side.theme;
                        side.line().put("Scan the QR code", theme.emphasis());
                        side.para(
                            "With your phone’s camera. No app yet? It opens the App Store or Google Play.",
                            MARGIN,
                            theme.muted(),
                        );
                        side.blank().blank();
                        side.line().put("Or ask from the app", theme.emphasis());
                        side.para("Press Pair next to this computer.", MARGIN, theme.muted());
                        side.blank();
                        waiting(side);
                    };
                    let page = page_of(link);
                    let drawn = beside(doc, link, rows, whole)
                        || page.is_some_and(|page| {
                            beside(doc, page, rows, |side| {
                                let theme = side.theme;
                                side.line().put("Get the app", theme.emphasis());
                                side.para(
                                    "Scan the QR code, or search the App Store or Google Play.",
                                    MARGIN,
                                    theme.muted(),
                                );
                                asks(side);
                            })
                        });
                    if !drawn {
                        // Too small for any code: the words, and how to make
                        // room.
                        doc.line().put("Get the app", theme.emphasis());
                        doc.para(
                            "Search for amux in the App Store or Google Play.",
                            MARGIN,
                            theme.muted(),
                        );
                        asks(doc);
                        if let Some(page) = page {
                            doc.blank();
                            room_for(doc, page, "to show a QR code");
                        }
                    }
                }
                None => {
                    doc.para("Making a code…", MARGIN, theme.faint());
                    waiting(doc);
                }
            }
        }
    }
    if let Some(other) = &pairing.other_paired {
        doc.para(&format!("{other} paired too."), MARGIN, theme.muted());
    }
}

fn keep(doc: &mut Doc, paired: Option<&str>, reachable: &SetupReachable) {
    let theme = doc.theme;
    let why = "Your phone can reach this computer only while it’s awake and amux is running.";
    match paired {
        Some(phone) => {
            doc.line()
                .put("✓ ", theme.ok())
                .put(format!("Paired with {phone}"), theme.emphasis());
            doc.para(
                "It can now follow, answer and start agents on this computer.",
                MARGIN,
                theme.muted(),
            );
            doc.blank();
            doc.heading("Keep it reachable");
            doc.para(why, MARGIN, theme.muted());
            doc.blank();
        }
        None => title(doc, "Keep this computer reachable", why),
    }
    if let Some(start) = &reachable.start_at_login {
        self::tick(doc, start, "Start amux when you log in", "");
    }
    self::tick(
        doc,
        &reachable.keep_awake,
        "Keep this computer awake while it’s plugged in",
        "On battery, only while an agent is working.",
    );
}

/// What works without an account, what one adds, and what that costs.
fn account_table(doc: &mut Doc) {
    let theme = doc.theme;
    let rows = [
        ("Your phone", "Connects", "Needs"),
        ("On this network", "directly", "nothing"),
        (
            "Anywhere else",
            "through amux’s relay",
            "Pro, same account on both",
        ),
    ];
    for (at, (phone, connects, needs)) in rows.into_iter().enumerate() {
        let ink = if at == 0 { theme.faint() } else { theme.text() };
        doc.line()
            .put(phone, ink)
            .pad_to(MARGIN + 18)
            .put(connects, ink)
            .pad_to(MARGIN + 42)
            .put(needs, ink);
    }
    doc.blank();
    doc.para(SAFE, MARGIN, theme.faint());
}

fn sign_in(
    doc: &mut Doc,
    step: &SetupStepView,
    sign_in: &SetupSignIn,
    account: Option<&AccountView>,
    rows: usize,
) {
    let theme = doc.theme;
    // The sign-in under way: approved in a browser, with the code to check.
    if let Some(signing) = account.and_then(|account| account.signing_in.as_ref()) {
        match &signing.code {
            Some(code) => {
                title(
                    doc,
                    "Sign in with any browser",
                    "Check that the page shows this code, then approve it there.",
                );
                doc.line().put(&code.code, theme.emphasis());
                doc.blank();
                let drawn = beside(doc, &code.page, rows, |side| {
                    let theme = side.theme;
                    side.line().put("Scan the QR code", theme.emphasis());
                    side.para("With your phone’s camera.", MARGIN, theme.muted());
                    side.blank();
                    side.line().put("Or go to", theme.muted());
                    side.line().put(&code.page, theme.code());
                });
                if !drawn {
                    doc.line().put("Go to", theme.muted());
                    doc.line().put(&code.page, theme.code());
                }
                doc.blank();
                doc.para("Waiting for you to sign in…", MARGIN, theme.faint());
            }
            None => {
                title(doc, "Sign in", "");
                doc.para("Starting sign-in…", MARGIN, theme.faint());
            }
        }
        doc.line().offer("cancel", &signing.cancel);
        return;
    }
    if let Some(offer) = &sign_in.offer {
        match offer {
            SignInOfferView::Received {
                device_name,
                email,
                account_name,
                accept,
                decline,
                ..
            } => {
                let who = if email.is_empty() {
                    account_name
                } else {
                    email
                };
                title(
                    doc,
                    &format!("Sign in as {who}?"),
                    &format!(
                        "{device_name} is signed in to this account and offers it here, so your phone can reach this computer from anywhere."
                    ),
                );
                account_table(doc);
                doc.line()
                    .offer("sign it in", accept)
                    .offer("use another account", decline);
            }
            SignInOfferView::MayMake {
                device_name,
                email,
                make,
                not_now,
                ..
            } => {
                title(
                    doc,
                    &format!("Sign in {device_name} too?"),
                    &format!(
                        "This computer is signed in as {email}. On the same account, {device_name} can connect from anywhere, not only on this network."
                    ),
                );
                account_table(doc);
                doc.para("Your phone will ask you to confirm.", MARGIN, theme.muted());
                doc.line()
                    .offer("sign it in", make)
                    .offer("not now", not_now);
            }
        }
        return;
    }
    if sign_in.signed_in {
        doc.line()
            .put("✓ ", theme.ok())
            .put("Signed in", theme.emphasis());
        doc.blank();
    } else {
        let why = match (&step.paired, step.order) {
            (_, SetupOrder::AccountFirst { .. }) => {
                "Your phone may not share a network with this computer. Signing in to amux lets it connect anyway.".to_owned()
            }
            (Some(phone), _) => format!(
                "{phone} already connects on this network. Signing in to amux lets it connect from anywhere else too."
            ),
            (None, _) => "On this network your phone connects without an account. Signing in to amux lets it connect from anywhere else too.".to_owned(),
        };
        title(
            doc,
            "Reach this computer from anywhere",
            &format!("Optional. {why}"),
        );
    }
    account_table(doc);
    if let Some(also) = &sign_in.also {
        doc.blank();
        self::tick(
            doc,
            &also.tick,
            &format!("Also sign in {}", also.name),
            "Your phone will ask you to confirm.",
        );
    }
    doc.blank();
    doc.line().offer("sign in", &sign_in.sign_in);
}

fn repositories(doc: &mut Doc, repositories: &SetupRepositories) {
    title(
        doc,
        "Where should agents work?",
        if repositories.rows.is_empty() {
            "New agents start in a repository. Settings adds the ones you work in."
        } else {
            "New agents offer the ticked ones first."
        },
    );
    for row in &repositories.rows {
        self::tick(doc, &row.tick, &crate::text::tilde(&row.path), "");
    }
    if let Some(bring_in) = &repositories.bring_in {
        doc.blank();
        let words = match repositories.recent_chats {
            1 => "Bring in 1 recent chat".to_owned(),
            many => format!("Bring in {many} recent chats"),
        };
        self::tick(
            doc,
            bring_in,
            &words,
            "From the last 30 days. Writing to one continues a copy, and the original stays as it is.",
        );
    }
    if let Some(can) = &repositories.sandboxes {
        doc.blank();
        super::sandboxes::can_run(doc, can);
    }
}
