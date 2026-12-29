//! What stands over the window wherever the person is, one thing at a time,
//! the most pressing first: what an agent is asked about before it goes, and
//! what did not happen.

use app_core::accounts::{SignInEnd, SignInOfferView};
use app_core::crashes::CrashesView;
use app_core::devices::ReplaceView;
use app_core::fleet::{AgentQuestion, FleetAct, NotDone, SandboxGoes};
use app_core::kit::{ChatId, Given, KeysTarget};
use app_core::sandboxes::SandboxSheet;
use app_core::secrets::{SecretSheet, SecretsPage};
use app_core::{Act, FieldId, FleetCard, Offer as Offered, Why};
use app_desk::{DeskScreen, Window};
use gui::el::{Align, El, Offer, column, mark, maybe, nothing, rich, row, space, words};
use gui::text::span;
use gui::window::Key;
use ui_parts::feed::leads;
use ui_state::DeleteWarning;
use wire::AgentNameProblem;

use crate::add_device::{choices, unpairs};
use crate::controls::{Controls, Tone, alert, button, harmless, sheet, small_button, spinner};
use crate::fields::{boxed, line_field};
use crate::forms::noted;
use crate::report::report;
use crate::screen::FromApp;
use crate::theme::*;
use crate::words::{fleet, notices, offer, why_not};
use crate::{Do, icons, middle, settings};

/// With what putting it away does, if it can be: not while what was asked for
/// is under way.
pub fn over(desk: &DeskScreen, app: &FromApp) -> Option<(Option<Do>, El<Do>)> {
    // It may be about whatever else is asked.
    if let Some(it) = &desk.pages.report {
        let (away, shown) = report(desk, it, app);
        return Some((offer(away).ready().cloned(), shown));
    }
    let (away, shown) = match sandbox_sheet(desk) {
        Some(sheet) => crate::sandboxes::asks(desk, sheet, app.now),
        None => asks(desk, app.around.command)?,
    };
    Some((offer(away).ready().cloned(), shown))
}

/// What is asked about sandboxes, once nothing is asked about an agent.
fn sandbox_sheet(desk: &DeskScreen) -> Option<&SandboxSheet> {
    let agents = desk.pages.agents.as_ref();
    let sheet = desk.pages.sandboxes_around.sheet.as_ref();
    sheet.filter(|_| agents.is_none_or(|it| it.question.is_none()))
}

/// Whether anything does over this window.
pub fn is_covered(desk: &DeskScreen, which: Window, mac: bool) -> bool {
    match which {
        Window::Main => {
            desk.pages.report.is_some()
                || sandbox_sheet(desk).is_some()
                || asks(desk, mac).is_some()
        }
        Window::Settings => settings::asked(desk, mac).is_some(),
    }
}

fn of_secrets(desk: &DeskScreen) -> Option<(&SecretsPage, &SecretSheet)> {
    let page = desk.pages.secrets.as_ref()?;
    Some((page, page.sheet.as_ref()?))
}

fn asks(desk: &DeskScreen, mac: bool) -> Option<(&Offered, El<Do>)> {
    let question = desk
        .pages
        .agents
        .as_ref()
        .and_then(|it| it.question.as_ref());
    Some(match question {
        Some(question) => asked(desk, question),
        None if let Some((page, sheet)) = of_secrets(desk) => (
            &sheet.put_away.act,
            crate::secrets::asks(page, sheet, desk.pages.keys.as_ref()),
        ),
        None => match of_devices(desk, mac).or_else(|| of_usage(desk)) {
            Some(asked) => asked,
            None => match told(desk) {
                Some(told) => told,
                None => {
                    let id = desk.frame.chat.as_ref()?;
                    let chat = desk.chats.get(id)?;
                    let stops = chat.card.as_ref().and_then(|card| card.stopping.as_ref());
                    match stops {
                        Some(question) => {
                            let agent = fleet::called(&chat.agent.name);
                            (&question.keep, crate::card::stops(question, agent))
                        }
                        None => {
                            let review = chat.parts.review.as_ref();
                            let review = review.and_then(crate::tools::asks);
                            let keys = desk.pages.keys.as_ref();
                            let terminal = chat.terminals.as_ref();
                            review.or_else(|| crate::tools::terminal_asks(id, terminal?, keys))?
                        }
                    }
                }
            },
        },
    })
}

fn asked<'a>(desk: &DeskScreen, question: &'a AgentQuestion) -> (&'a Offered, El<Do>) {
    match question {
        AgentQuestion::Settle {
            card,
            warning,
            settle,
            cancel,
        } => {
            let answers = vec![
                harmless("Cancel", offer(cancel)),
                button("Settle", Tone::Destroys, offer(settle)),
            ];
            let title = format!("Settle {}?", fleet::name(card));
            (
                cancel,
                alert(title, fleet::settling(card, warning), answers),
            )
        }
        AgentQuestion::Rename {
            card,
            name,
            refused,
            rename,
            cancel,
        } => (cancel, renames(desk, card, name, refused, [cancel, rename])),
        AgentQuestion::Delete {
            card,
            warning,
            copies,
            sandbox,
            delete,
            cancel,
        } => {
            let goes = (warning.as_ref(), copies.as_ref(), sandbox.as_ref());
            (cancel, deletes(card, goes, [cancel, delete]))
        }
    }
}

/// What a device is asked about, while Devices is in front.
fn of_devices(desk: &DeskScreen, mac: bool) -> Option<(&Offered, El<Do>)> {
    let list = desk.pages.devices.as_ref()?;
    let choosing = list.choosing.as_ref();
    if let Some(it) = &list.replace {
        return Some((&it.done, replaces(it)));
    }
    if let Some(it) = &list.unpair {
        return Some((&it.cancel, unpairs(it, mac)));
    }
    choosing.map(|it| (&it.cancel, choices(desk, it, &list.profile, mac)))
}

/// What a lost device had, each with the page it is replaced on.
fn replaces(it: &ReplaceView) -> El<Do> {
    let rows = it.things.iter().map(|thing| {
        let open = small_button("Open Page", Tone::Quiet, offer(&thing.open));
        let open = open.name(format!("Open the page for {}", thing.name));
        noted(&thing.name, &thing.detail, [open])
    });
    let rows = crate::forms::card(rows);
    sheet(
        &it.title,
        column([
            words(span(it.title.clone(), READING.weight(SEMIBOLD), TEXT)),
            words(span(it.detail.clone(), BODY, SECONDARY)),
            rows,
            row([space(), button("Done", Tone::Primary, offer(&it.done))]),
        ])
        .gap(14.0)
        .width(SHEET + 40.0)
        .pad(20.0),
    )
}

/// What the Usage page asks before it spends something that cannot be had
/// back.
fn of_usage(desk: &DeskScreen) -> Option<(&Offered, El<Do>)> {
    let question = desk.pages.usage.as_ref()?.question.as_ref()?;
    Some((&question.no, crate::usage::redeems(question)))
}

fn renames(
    desk: &DeskScreen,
    card: &FleetCard,
    name: &Given,
    why: &Option<NotDone>,
    [cancel, rename]: [&Offered; 2],
) -> El<Do> {
    let title = format!("Rename “{}”", fleet::name(card));
    let profile = desk.pages.agents.as_ref().map(|it| it.profile.clone());
    let chat = ChatId {
        profile: profile.clone().unwrap_or_default().0,
        agent: card.agent.clone(),
    };
    let to = profile.unwrap_or_default();
    let typed = move |edit| Act::Fleet(to.clone(), FleetAct::Name(edit));
    let field = line_field(("rename", &chat), name, BODY, typed)
        .placeholder("Name")
        .on(Key::Enter, offer(rename).ready().cloned());
    let at = KeysTarget::Field(FieldId::AgentName(chat));
    let field = boxed(field, "Name", at, desk.pages.keys.as_ref());
    let refused = match rename {
        // An empty field says enough itself.
        Offered::Disabled(Why::NotAName(AgentNameProblem::Empty)) => None,
        Offered::Disabled(why @ Why::NotAName(_)) => Some(format!("{}.", why_not(why))),
        _ => why.as_ref().map(fleet::not_renamed),
    };
    let refused = crate::fields::refused(refused);
    asks_name(&title, field, refused, [cancel, rename])
}

/// Asks for a new name.
pub fn asks_name(
    title: &str,
    field: El<Do>,
    refused: El<Do>,
    [cancel, rename]: [&Offered; 2],
) -> El<Do> {
    sheet(
        title,
        column([
            words(span(title.to_owned(), READING.weight(SEMIBOLD), TEXT)),
            field,
            refused,
            row([
                space(),
                button("Cancel", Tone::Quiet, offer(cancel)),
                button("Rename", Tone::Primary, offer(rename)),
            ])
            .gap(8.0),
        ])
        .gap(14.0)
        .width(SHEET)
        .pad(20.0),
    )
}

fn deletes(
    card: &FleetCard,
    (warning, copies, sandbox): (
        Option<&DeleteWarning>,
        Option<&String>,
        Option<&SandboxGoes>,
    ),
    [cancel, delete]: [&Offered; 2],
) -> El<Do> {
    let title = format!("Delete “{}”?", fleet::name(card));
    let looking = sandbox.is_some_and(|goes| goes.checking);
    let checking = looking || warning == Some(&DeleteWarning::Checking);
    let delete = match checking {
        true => Offer::Off("Checking what gets deleted…".to_owned()),
        false => offer(delete),
    };
    let tile = middle(mark(icons::TRASH_2, 18.0, SECONDARY))
        .size(36.0, 36.0)
        .round(CONTROL)
        .fill(QUIET)
        .stiff();
    let said = fleet::deleting(card, warning, sandbox);
    let branch = match warning {
        Some(DeleteWarning::Goes(goes)) => goes.branch.as_deref(),
        _ => None,
    };
    // The branch's name is told from the words around it by its letters.
    let around = branch.and_then(|branch| Some((said.split_once(branch)?, branch)));
    let set = |said: &str, set| span(said.to_owned(), set, SECONDARY);
    let spans = match around {
        Some(((before, after), branch)) => {
            vec![
                set(before, BODY),
                set(branch, SMALL_CODE).whole(),
                set(after, BODY),
            ]
        }
        None => vec![set(&said, BODY)],
    };
    let said = column([
        words(span(title.clone(), READING.weight(SEMIBOLD), TEXT)),
        rich(spans),
        maybe(copies, |copies| {
            words(span(copies.clone(), BODY, SECONDARY))
        }),
        column(
            sandbox
                .into_iter()
                .flat_map(|goes| &goes.unpushed)
                .map(|line| words(span(format!("•  {line}"), BODY, TEXT))),
        ),
    ]);
    sheet(
        &title,
        column([
            row([tile, said.gap(6.0).grow()])
                .gap(14.0)
                .cross(Align::Start),
            row([
                maybe(
                    checking.then_some(match looking {
                        true => "Checking for work that isn’t pushed",
                        false => "Checking for uncommitted changes",
                    }),
                    spinner,
                ),
                space(),
                harmless("Cancel", offer(cancel)),
                button("Delete", Tone::Destroys, delete),
            ])
            .gap(8.0),
        ])
        .gap(18.0)
        .width(SHEET)
        .pad(20.0),
    )
}

/// What there is to say wherever the person is.
fn told(desk: &DeskScreen) -> Option<(&Offered, El<Do>)> {
    let pages = &desk.pages;
    let does = |name: &str, tone, does: &Offered| button(name, tone, offer(does));
    let main = |name: &str, act: &Offered| does(name, Tone::Primary, act).key(Key::Enter);
    match &pages.crashes {
        Some(CrashesView::MaySend {
            send,
            always_send,
            dont_send,
            ..
        }) => {
            let answers = vec![
                harmless("Don’t Send", offer(dont_send)),
                does("Always Send", Tone::Quiet, always_send),
                does("Send", Tone::Primary, send),
            ];
            let detail = "Send a report so it can be fixed? It says where amux stopped, never \
                          your chats, code, or file names.";
            let title = "amux quit unexpectedly".to_owned();
            return Some((dont_send, alert(title, detail.to_owned(), answers)));
        }
        Some(CrashesView::NotSent {
            why,
            try_again,
            dont_send,
        }) => {
            let answers = vec![
                harmless("Cancel", offer(dont_send)),
                does("Try Again", Tone::Primary, try_again),
            ];
            let title = "The report wasn’t sent".to_owned();
            return Some((dont_send, alert(title, notices::not_taken(why), answers)));
        }
        None => {}
    }
    let ok = |title: String, detail: String, away| {
        Some((away, alert(title, detail, vec![main("OK", away)])))
    };
    if let Some(account) = &pages.account {
        match &account.end {
            Some(SignInEnd::Failed {
                why,
                try_again,
                put_away,
            }) => {
                let answers = vec![
                    does("OK", Tone::Quiet, put_away),
                    main("Try Again", try_again),
                ];
                let title = "Sign-in didn’t finish".to_owned();
                return Some((put_away, alert(title, notices::not_taken(why), answers)));
            }
            Some(SignInEnd::SomebodyElse {
                wanted,
                came,
                keep,
                let_go,
            }) => {
                let answers = vec![
                    harmless("Let It Go", offer(let_go)),
                    does(&format!("Keep {came}"), Tone::Primary, keep),
                ];
                let detail = format!(
                    "This device was signing back in to {wanted}, and {came} came back. Keep \
                     {came}, or let it go and stay signed out."
                );
                let title = format!("Signed in as {came}");
                return Some((let_go, alert(title, detail, answers)));
            }
            None => {}
        }
        if let Some(it) = &account.problem {
            let title = notices::account_change(it.what, &it.email);
            return ok(title, notices::not_taken(&it.why), &it.put_away);
        }
        if let Some(it) = &account.offer_not_made {
            let title = format!("{} wasn’t offered the account", it.device_name);
            return ok(title, notices::not_taken(&it.why), &it.put_away);
        }
        // Setting up asks it on a step of its own.
        let setting_up = pages.setup.as_ref().is_some_and(|it| it.step.is_some());
        if let Some(SignInOfferView::MayMake {
            device_name,
            email,
            make,
            not_now,
            ..
        }) = account.offer.as_ref().filter(|_| !setting_up)
        {
            let into = match &**email {
                "" => format!("{device_name} can use this device’s account"),
                email => format!("{device_name} can sign in as {email}"),
            };
            let detail = format!(
                "{into}, so with Pro it reaches this device from any network. It asks you to \
                 confirm."
            );
            let answers = vec![
                harmless("Not Now", offer(not_now)),
                does(&format!("Sign In {device_name}"), Tone::Primary, make),
            ];
            let title = format!("Sign {device_name} in too?");
            return Some((not_now, alert(title, detail, answers)));
        }
    }
    let trouble = pages.agents.as_ref()?.trouble.as_ref()?;
    let why = notices::not_done(&trouble.why);
    let why = match &*trouble.device {
        "" => why,
        device => format!("{why} ({device})"),
    };
    let title = format!("{}: {}", notices::change(trouble.what), trouble.name);
    ok(title, why, &trouble.put_away)
}

/// A command in a terminal that waits to be given a key, over whatever the
/// person is at: they may have typed it on another device just now. No key
/// answers it, for one pressed as it comes up is meant for something else.
pub fn typed(desk: &DeskScreen, app: &FromApp) -> El<Do> {
    maybe(desk.pages.typed.as_ref(), |it| {
        let by = crate::asks::ByKey {
            wanted: desk.pages.keys.as_ref(),
            writes: false,
            answers: false,
            mac: app.around.command,
        };
        let leads = leads(&it.place, &None);
        let patches = &app.drawn.patches;
        crate::asks::asks(&it.place, &it.asks, &Offered::Hidden, by, &leads, patches)
            .most_width(440.0)
            .side(Align::End)
            .level(Align::Start)
    })
}

/// An agent that was not started while the person was elsewhere, and the way
/// back to where what was written waits.
pub fn not_made(desk: &DeskScreen) -> El<Do> {
    let Some(notice) = &desk.frame.not_made else {
        return nothing();
    };
    let it = &notice.not_made;
    let open = match it.on_page {
        true => button(
            "Open New Agent",
            Tone::Quiet,
            offer(&desk.frame.menu.new_agent),
        ),
        false => nothing(),
    };
    let away = middle(mark(icons::X, 12.0, TERTIARY))
        .size(20.0, 20.0)
        .round(TAG)
        .name("Dismiss")
        .help("Dismiss")
        .pressable(offer(&notice.put_away));
    let title = format!("“{}…” wasn’t started", it.begins);
    row([
        mark(icons::TRIANGLE_ALERT, 14.0, FAILURE),
        column([
            words(span(title, BODY.weight(MEDIUM), TEXT)).lines(1),
            words(span(notices::not_started(&it.why), SMALL, SECONDARY)),
        ])
        .gap(2.0)
        .grow(),
        open,
        away.stiff(),
    ])
    .gap(10.0)
    .pads([11.0, 10.0, 11.0, 14.0])
    .most_width(520.0)
    .fill(RAISED)
    .border(1.0, LINE)
    .round(CARD_CORNER)
    .shadow(FLOATING)
    .side(Align::Middle)
    .level(Align::End)
}
