//! The settings, in a window of their own: this device's, the accounts on
//! it, and its records to save.

use std::sync::Arc;

use app_core::accounts::{LeavingQuestion, ProfileLine, SigningInView};
use app_core::kit::KeysTarget;
use app_core::reports::ExportView;
use app_core::settings::{ExperimentLine, SettingLines, SettingsAct, SettingsPage, SwitchLine};
use app_core::{Act, FieldId, Offer as Offered};
use app_desk::DeskScreen;
use gui::el::{Align, El, Offer, Opens, column, layers, mark, maybe, nothing, row, scroll, words};
use gui::paint::Pixels;
use gui::text::span;
use gui::window::{Key, KeyPress};

use crate::controls::{
    Controls, Tone, alert, button, dismiss, harmless, small_button, spinner, switch, typed_in,
    waiting,
};
use crate::faces::Faces;
use crate::fields::line_field;
use crate::forms::{group, noted};
use crate::menus::for_shortcuts;
use crate::screen::FromApp;
use crate::shortcuts::shortcuts;
use crate::theme::*;
use crate::tile::face;
use crate::words::fleet::folder;
use crate::words::{capital, here, notices, offer, settings as said};
use crate::{Do, Folders, icons, middle, secrets};

/// The widest it is.
const WIDEST: f32 = 540.0;

/// Where shortcuts are made with Command the device is a Mac.
pub fn settings(desk: &DeskScreen, app: &FromApp) -> El<Do> {
    let mac = app.around.command;
    // The window is there before its screen is.
    let page = desk.pages.settings.as_ref();
    let shown = match page {
        Some(page) => match &page.settings {
            Some(lines) => read(desk, page, lines, &app.drawn.faces, mac),
            None if page.unread => not_running(),
            None => waiting("Connecting"),
        },
        None => waiting("Connecting"),
    };
    let shown = column([shown]).grow_down();
    // A window beside the main one goes at Escape, but on the Mac.
    let shown = match mac {
        true => shown,
        false => {
            let close = offer(&desk.frame.windows.close_settings);
            let close = close.ready().cloned();
            let keys = move |press: &KeyPress| close.clone().filter(|_| press.key == Key::Escape);
            shown.keys(keys).takes_keys(Some("settings"))
        }
    };
    let whole = match mac {
        true => column([shown]).fill(CONTENT),
        false => framed(shown),
    };
    match asked(desk, mac).or_else(|| shortcuts(desk, app)) {
        Some((away, sheet)) => whole.opens(Opens::Middle, away, sheet),
        None => whole,
    }
}

/// In the main window's frame, where the system's own title bar would be of
/// another look and colour beside it.
fn framed(shown: El<Do>) -> El<Do> {
    let name = words(span("Settings", ROW.weight(MEDIUM), TEXT)).lines(1);
    let card = shown
        .fill(CONTENT)
        .border(1.0, EDGE)
        .round(CARD_CORNER)
        .clip();
    column([
        row([name])
            .pad_xy(26.0 + GAP, 0.0)
            .height(TITLE_ROW)
            .moves_window(),
        column([card]).grow_down().pads([0.0, GAP, GAP, GAP]),
    ])
}

fn not_running() -> El<Do> {
    middle(
        column([
            words(span("amux isn’t running", READING.weight(SEMIBOLD), TEXT)),
            words(span("Its settings show once it answers.", BODY, SECONDARY)),
        ])
        .gap(8.0)
        .cross(Align::Middle),
    )
    .grow_down()
}

fn read(
    desk: &DeskScreen,
    page: &SettingsPage,
    lines: &SettingLines,
    faces: &Faces,
    mac: bool,
) -> El<Do> {
    let stale = "amux isn’t answering, so these may be out of date.";
    let stale = maybe(page.unread.then_some(stale), |said| {
        words(span(said, SMALL, CAUTION))
    });
    let export = desk.pages.export.as_ref();
    let problem = maybe(page.problem.as_ref(), |it| {
        let what = said::not_changed(&it.setting);
        let why = format!("{what}: {}", notices::not_taken(&it.why));
        row([
            words(span(why, BODY, FAILURE)).grow().selects(),
            dismiss(offer(&it.put_away)),
        ])
        .gap(8.0)
        .cross(Align::Start)
        .pad_xy(24.0, 12.0)
    });
    let parts = column([
        stale,
        device(desk, lines, mac),
        repositories(lines),
        maybe(desk.pages.secrets.as_ref(), secrets::secrets),
        keyboard(mac),
        improve(lines),
        accounts(desk, faces, mac),
        experiments(&lines.experiments),
        maybe(export, records),
    ])
    .gap(28.0)
    .pad(24.0)
    .grow()
    .most_width(WIDEST)
    .side(Align::Middle);
    // The page is taller than its window, and a change that did not take has
    // to be seen wherever in it the person made it.
    column([scroll("settings", column([parts])), problem]).grow_down()
}

fn switched(name: &str, note: &str, it: &SwitchLine) -> El<Do> {
    noted(name, note, [switch(name, it.on, offer(&it.flip))])
}

fn device(desk: &DeskScreen, lines: &SettingLines, mac: bool) -> El<Do> {
    let typed = |edit| Act::Settings(SettingsAct::NameTyped(edit));
    let take = Do::from(Act::Settings(SettingsAct::TakeName));
    let name = line_field("device name", &lines.name, BODY, typed)
        .placeholder("Name")
        .hugs()
        .on(Key::Enter, Some(take));
    // A name as it was leaves Escape to the window.
    let name = match offer(&lines.leave_name).ready() {
        Some(leave) => name.on(Key::Escape, Some(leave.clone())),
        None => name,
    };
    let at = KeysTarget::Field(FieldId::DeviceName);
    let name = typed_in(name.el([]), at, desk.pages.keys.as_ref()).name("Name");
    let here = here(mac);
    group(
        &capital(here),
        [
            noted(
                "Name",
                &format!("How {here} appears on your other devices."),
                [name.most_width(200.0).stiff()],
            ),
            maybe(lines.start_at_login.as_ref(), |it| {
                switched("Start amux when you log in", "", it)
            }),
            switched(
                &format!("Keep {here} awake while it’s plugged in"),
                "On battery, only while an agent is working.",
                &lines.keep_awake,
            ),
        ],
        "",
    )
}

fn keyboard(mac: bool) -> El<Do> {
    let keys = for_shortcuts(mac).said(mac);
    let show = small_button("Show", Tone::Quiet, Offer::Ready(Do::Shortcuts));
    let note = format!("{keys} lists them from anywhere.");
    group("Keyboard", [noted("Shortcuts", &note, [show])], "")
}

fn repositories(lines: &SettingLines) -> El<Do> {
    let kept = lines.repositories.iter();
    let kept = kept.map(|it| repository(&it.path, Some(&it.remove)));
    let adding = lines.adding.iter().map(|path| repository(path, None));
    let mut rows: Vec<_> = kept.chain(adding).collect();
    if rows.is_empty() {
        rows.push(noted("None added yet", "", []));
    }
    let note = "Offered first when you start an agent, here or from your phone.";
    let pick = Offer::Ready(Do::PickFolders(Folders::Settings));
    let under = row([
        words(span(note, SMALL, SECONDARY)).grow(),
        small_button("Add Repository…", Tone::Quiet, pick),
    ]);
    let under = under.gap(12.0).cross(Align::Start).pad_xy(2.0, 0.0);
    column([group("Repositories", rows, ""), under]).gap(8.0)
}

/// Its name over where it is. The one being added cannot be removed yet.
fn repository(path: &str, remove: Option<&Offered>) -> El<Do> {
    let shown = folder(path);
    let (parent, name) = match shown.rfind(['/', '\\']) {
        Some(at) => (&shown[..at], &shown[at + 1..]),
        None => ("", &*shown),
    };
    let end = match remove {
        Some(remove) => {
            let name = format!("Remove {shown}");
            middle(mark(icons::X, 12.0, SECONDARY))
                .size(24.0, 24.0)
                .round(TAG)
                .on_hover()
                .name(name.clone())
                .help(name)
                .pressable(offer(remove))
        }
        None => middle(spinner("Being added")).size(24.0, 24.0),
    };
    let said = column([
        words(span(name.to_owned(), BODY, TEXT)).lines(1),
        words(span(parent.to_owned(), SMALL, SECONDARY)).cut_middle(),
    ]);
    row([
        mark(icons::FOLDER, 14.0, SECONDARY),
        said.gap(2.0).grow().help(path),
        end.stiff(),
    ])
    .gap(10.0)
    .pads([8.0, 8.0, 8.0, 14.0])
    .hover_group()
    .id(path)
}

fn improve(lines: &SettingLines) -> El<Do> {
    let note = "Nightly builds send usage counts and reports, so both stay on while you get them.";
    group(
        "Help improve amux",
        [
            switched(
                "Send usage counts",
                "Counts and choices. Never your chats, code, or file names.",
                &lines.telemetry,
            ),
            switched(
                "Send a report automatically when something goes wrong",
                "Never your chats, code, or file names.",
                &lines.auto_reports,
            ),
            switched(
                "Nightly builds",
                "Newer builds every few hours, ahead of stable.",
                &lines.nightly,
            ),
        ],
        if lines.nightly.on { note } else { "" },
    )
}

fn accounts(desk: &DeskScreen, faces: &Faces, mac: bool) -> El<Do> {
    let front = desk.pages.account.as_ref();
    let signing = front.and_then(|front| front.signing_in.as_ref());
    let all = desk.pages.accounts.as_ref().map(|it| &it.accounts[..]);
    let all = all.or(front.map(|front| std::slice::from_ref(&front.account)));
    let all = all.unwrap_or_default();
    let mut rows: Vec<_> = all
        .iter()
        .map(|it| {
            let signing = signing.filter(|_| it.signing_in || it.in_front);
            account(it, faces.of(it), signing, all.len() > 1, mac)
        })
        .collect();
    if rows.is_empty() {
        rows.push(noted("Waiting for amux…", "", []));
    }
    group("Accounts", rows, "")
}

/// `others` where it is one of several, and which is in use has to be said.
fn account(
    it: &ProfileLine,
    picture: Option<&Arc<Pixels>>,
    signing: Option<&SigningInView>,
    others: bool,
    mac: bool,
) -> El<Do> {
    let name = [&it.name, &it.email, &it.label];
    let name = name.into_iter().find(|name| !name.is_empty());
    let name = name.map_or("", String::as_str);
    let front = others && it.in_front && signing.is_none();
    let (under, does) = match signing {
        Some(signing) => (
            row([
                words(span("Continue in your browser…", SMALL, SECONDARY)).lines(1),
                maybe(signing.code.as_ref(), |it| code(&it.code)),
            ])
            .gap(6.0),
            vec![small_button("Cancel", Tone::Quiet, offer(&signing.cancel))],
        ),
        None => {
            let does = [
                ("Use", &it.switch),
                ("Get Pro…", &it.get_pro),
                ("Sign In…", &it.sign_in),
                ("Sign Out", &it.sign_out),
                ("Remove…", &it.remove),
            ];
            let does = does.map(|(name, does)| small_button(name, Tone::Quiet, offer(does)));
            let standing = words(span(said::standing(it, mac), SMALL, SECONDARY));
            (standing, does.into())
        }
    };
    let title = row([
        words(span(name.to_owned(), BODY, TEXT)).lines(1),
        maybe(front.then_some("In use"), |said| {
            words(span(said, CAPTION, TERTIARY)).lines(1).stiff()
        }),
    ]);
    row([
        face(name, picture, 28.0),
        column([title.gap(6.0), under]).gap(2.0).grow(),
        row(does).gap(12.0).stiff(),
    ])
    .gap(12.0)
    .pad_xy(14.0, 10.0)
    .id(&it.profile)
}

/// What the page the browser opened is to show too.
pub fn code(code: &str) -> El<Do> {
    layers([
        words(span(code.to_owned(), SMALL_CODE.weight(SEMIBOLD), TEXT))
            .lines(1)
            .selects(),
    ])
    .pad_xy(6.0, 1.0)
    .round(TAG)
    .fill(WELL)
    .stiff()
}

fn experiments(all: &[ExperimentLine]) -> El<Do> {
    if all.is_empty() {
        return nothing();
    }
    let rows = all.iter().map(|it| {
        let name = capital(&it.name);
        match it.applying {
            true => noted(
                &name,
                &it.description,
                [
                    spinner(""),
                    words(span("Applying…", BODY, SECONDARY)).lines(1),
                ],
            ),
            false => switched(&name, &it.description, &it.switch),
        }
    });
    let restarts = "amux restarts to apply the change. Agents keep running.";
    let applying = all.iter().any(|it| it.applying);
    group("Experiments", rows, if applying { restarts } else { "" })
}

fn records(it: &ExportView) -> El<Do> {
    let save = small_button("Save…", Tone::Quiet, offer(&it.export));
    group(
        "Troubleshooting",
        [
            noted(
                "Save amux’s records",
                "A file of what amux noted, to send with a problem you report.",
                [save],
            ),
            maybe(it.failed.as_ref(), |why| {
                noted("The records weren’t saved", &notices::not_taken(why), [])
            }),
        ],
        "",
    )
}

/// What is asked over the settings, with what putting it away does.
pub(crate) fn asked(desk: &DeskScreen, mac: bool) -> Option<(Option<Do>, El<Do>)> {
    if let Some(page) = &desk.pages.secrets
        && let Some(sheet) = &page.sheet
    {
        let shown = secrets::asks(page, sheet, desk.pages.keys.as_ref());
        return Some((offer(&sheet.put_away.act).ready().cloned(), shown));
    }
    let quiet = |does: &Offered| harmless("Cancel", offer(does));
    let nightly = desk.pages.settings.as_ref();
    let nightly = nightly.and_then(|it| it.nightly_question.as_ref());
    let question = desk.pages.accounts.as_ref();
    let question = question.and_then(|it| it.question.as_ref());
    let (away, shown) = match (nightly, question) {
        (Some(it), _) => {
            let detail = "Nightly builds send usage counts and reports automatically, so both \
                          turn on.";
            let on = button("Turn On", Tone::Primary, offer(&it.yes));
            let title = "Turn on nightly builds?".to_owned();
            (
                &it.no,
                alert(title, detail.to_owned(), vec![quiet(&it.no), on]),
            )
        }
        (
            None,
            Some(LeavingQuestion::Remove {
                email,
                remove,
                cancel,
                ..
            }),
        ) => {
            let title = match &**email {
                "" => "Remove this account?".to_owned(),
                email => format!("Remove {email}?"),
            };
            let detail = format!(
                "{} forgets the account’s devices. The account and its agents stay.",
                capital(here(mac))
            );
            let go = button("Remove", Tone::Destroys, offer(remove));
            (cancel, alert(title, detail, vec![quiet(cancel), go]))
        }
        (
            None,
            Some(LeavingQuestion::Renews {
                email,
                at,
                stop,
                cancel,
                ..
            }),
        ) => {
            let title = match &**email {
                "" => "The subscription renews".to_owned(),
                email => format!("{email}’s subscription renews"),
            };
            let detail = format!(
                "Nothing is deleted while a subscription renews. Stop it on {} first.",
                said::seller(*at)
            );
            let go = button("Stop Renewing…", Tone::Primary, offer(stop));
            (cancel, alert(title, detail, vec![quiet(cancel), go]))
        }
        // An account is deleted from the phone alone.
        (None, Some(LeavingQuestion::Delete { .. }) | None) => return None,
    };
    Some((offer(away).ready().cloned(), shown))
}
