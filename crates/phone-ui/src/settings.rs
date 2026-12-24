//! Settings: the accounts, what is this phone's own, and where to get help.

use app_core::accounts::{AccountView, AccountsView, ProfileLine, Standing};
use app_core::kit::Notifying;
use app_core::notifications::NotificationsView;
use app_core::reports::ExportView;
use app_core::settings::{Appearance, AppearanceView, SettingLines, SettingsPage};
use app_phone::{PhoneIntent, PhonePage};
use gui::brush::Drawing;
use gui::el::{El, Item, Offer, by_hand, column, mark, maybe, nothing, row, words};
use gui::geom::rect;
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::look::SEMIBOLD;
use ui_parts::said::{count_of, offer};
use ui_parts::{icons, middle, notices};

use crate::FromApp;
use crate::controls::pills;
use crate::does::Do;
use crate::look::*;
use crate::rows::*;

const SUPPORT: &str = "https://amux.sh/support";

/// What the settings page is made from.
pub struct Settings<'a> {
    pub page: Option<&'a SettingsPage>,
    pub accounts: Option<&'a AccountsView>,
    pub account: Option<&'a AccountView>,
    pub appearance: Option<&'a AppearanceView>,
    pub notifications: Option<&'a NotificationsView>,
    pub export: Option<&'a ExportView>,
}

pub fn settings(view: Settings, app: &FromApp) -> El<Do> {
    let look = app.look;
    let named: Vec<_> = view
        .accounts
        .iter()
        .flat_map(|accounts| &accounts.accounts)
        .filter(|line| line.standing != Standing::NoAccount)
        .collect();
    let front = named.iter().find(|line| line.in_front);
    let parts = [
        maybe(view.accounts, |accounts| {
            listed(look, accounts, &named, view.account)
        }),
        maybe(front, |front| chosen(look, front)),
        phone(look, &view),
        help(look, view.export),
    ];
    page(app, "settings", parts)
}

/// The name an account goes by.
pub fn called(line: &ProfileLine) -> &str {
    [&line.name, &line.email, &line.label]
        .into_iter()
        .find(|name| !name.is_empty())
        .map_or("", String::as_str)
}

/// The accounts this phone knows, and the way to one more.
fn listed(
    look: &Look,
    accounts: &AccountsView,
    named: &[&ProfileLine],
    account: Option<&AccountView>,
) -> El<Do> {
    let mut rows: Vec<_> = named.iter().map(|line| one(look, line)).collect();
    // A sign-in that adds an account has no row of its own to show it on.
    let adding = accounts
        .accounts
        .iter()
        .any(|line| line.standing == Standing::NoAccount && line.signing_in)
        || account.is_some_and(|it| it.signing_in.is_some())
            && !named.iter().any(|line| line.signing_in);
    if adding {
        rows.push(signing_in(look));
    } else if named.is_empty() {
        let unbound = accounts.accounts.iter().find(|line| {
            line.standing == Standing::NoAccount && !matches!(line.sign_in, app_core::Offer::Hidden)
        });
        let does = unbound.map_or(&accounts.add, |line| &line.sign_in);
        rows.push(begins(look, icons::CIRCLE_USER, "Sign In", offer(does)));
    } else {
        rows.push(begins(
            look,
            icons::PLUS,
            "Add Account",
            offer(&accounts.add),
        ));
    }
    let why = named.is_empty().then(|| {
        margin([words(span(
            "With an account, this phone can reach your devices through the relay, and a \
             subscription bought on amux.sh carries over.",
            look.caption,
            FAINT,
        ))])
    });
    column([
        section(look, "Accounts", None),
        group(look, AFTER_DISC, rows),
        maybe(why, |why| why),
    ])
    .gap(8.0)
}

/// An account's row, under which the line starts past its picture.
const AFTER_DISC: f32 = 16.0 + DISC + 14.0;
const DISC: f32 = 32.0;

fn begins(look: &Look, icon: Drawing, said: &str, does: Offer<Do>) -> El<Do> {
    if matches!(does, Offer::Hidden) {
        return nothing();
    }
    let lead = middle(mark(icon, look.grown(20.0), ACCENT)).width(DISC);
    let what = words(span(said.to_owned(), look.body, ACCENT));
    row([lead.stiff(), what.grow()])
        .gap(14.0)
        .pad_xy(16.0, 12.0)
        .least(0.0, look.grown(48.0))
        .held(HELD)
        .name(said.to_owned())
        .press(does)
}

pub fn signing_in(look: &Look) -> El<Do> {
    let lead = middle(dot(ACCENT)).width(DISC).stiff();
    let what = words(span("Signing in…", look.body, INK));
    row([lead, what.grow()])
        .gap(14.0)
        .pad_xy(16.0, 12.0)
        .least(0.0, look.grown(48.0))
}

/// The disc an account is known by at a glance.
fn disc(look: &Look, line: &ProfileLine) -> El<Do> {
    let initials: String = called(line).chars().take(2).collect();
    let signed_in = line.standing != Standing::SignedOut;
    let (ground, ink) = match signed_in {
        true => (ACCENT, ON_ACCENT),
        false => (SUNKEN, MUTED),
    };
    // A mark, not words to read: it stays its size at any text size, and
    // leaves the address the room.
    let set = look.caption.sized(13.0).weight(SEMIBOLD);
    middle(words(span(initials.to_uppercase(), set, ink)).lines(1))
        .size(DISC, DISC)
        .stiff()
        .round(DISC / 2.0)
        .fill(ground)
}

/// An account: press it to put it in front, or to sign back in.
pub fn one(look: &Look, line: &ProfileLine) -> El<Do> {
    let name = called(line);
    let signed_out = line.standing == Standing::SignedOut;
    let under = match line.standing {
        Standing::SignedOut => "Signed out".to_owned(),
        Standing::SignInAgain => "Sign in again".to_owned(),
        Standing::NeedsUpdate => "Update amux to stay connected".to_owned(),
        Standing::Connecting => "Connecting…".to_owned(),
        _ => match &line.seen {
            Some(seen) => count_of(seen.devices, "device"),
            None => line.email.clone(),
        },
    };
    let ink = if signed_out { MUTED } else { INK };
    let what = noted(look, name, look.body, ink, Some(&under));
    let need = line.seen.as_ref().map_or(0, |seen| seen.need_you);
    let trail = if line.signing_in {
        row([
            dot(ACCENT),
            words(span("Signing in…", look.caption, INK)).lines(1),
        ])
        .gap(6.0)
    } else if line.in_front {
        mark(icons::CHECK, look.grown(17.0), ACCENT)
    } else if signed_out {
        words(span("Sign In", look.caption, ACCENT)).lines(1)
    } else if need > 0 {
        let count = words(span(need.to_string(), look.small_mono, ON_ACCENT)).lines(1);
        middle(count)
            .height(look.grown(20.0))
            .pad_xy(7.0, 0.0)
            .round(look.grown(10.0))
            .fill(ACCENT)
    } else {
        nothing()
    };
    let does = match signed_out {
        true => offer(&line.sign_in),
        false => offer(&line.switch),
    };
    let does = if line.signing_in { Offer::Hidden } else { does };
    let whole = row([disc(look, line), what.grow(), trail.stiff()])
        .gap(14.0)
        .pad_xy(16.0, 11.0)
        .held(HELD)
        .name(format!("{name}, {under}"))
        .role(Role::RadioButton)
        .on(line.in_front);
    let whole = match does {
        Offer::Hidden => whole,
        does => whole.press(does),
    };
    match offer(&line.remove) {
        Offer::Hidden => whole,
        remove => whole.second_menu(vec![
            Item::new("Remove from This Phone", remove).warns(true),
        ]),
    }
}

/// What can be done with the account in front.
fn chosen(look: &Look, line: &ProfileLine) -> El<Do> {
    let pro = line.standing == Standing::Pro
        || line.standing != Standing::Free && line.seen.as_ref().is_some_and(|seen| seen.pro);
    let value = if pro { "Subscribed" } else { "Not subscribed" };
    let open = Offer::Ready(Do::Core(PhoneIntent::Open(PhonePage::Pro)));
    let pro = field(look, "Pro", value, true)
        .held(HELD)
        .name(format!("Pro, {value}"))
        .press(open);
    let does = |said: &str, ink, does: Offer<Do>| match does {
        Offer::Hidden => nothing(),
        does => action(look, None, said, ink)
            .held(HELD)
            .name(said.to_owned())
            .press(does),
    };
    let rows = [
        pro,
        does("Sign Out", ACCENT, offer(&line.sign_out)),
        does("Remove from This Phone", ACCENT, offer(&line.remove)),
        does("Delete Account", REMOVED, offer(&line.delete)),
    ];
    column([section(look, called(line), None), group(look, PLAIN, rows)]).gap(8.0)
}

/// The things that belong to the phone rather than to any account.
fn phone(look: &Look, view: &Settings) -> El<Do> {
    let lines = view.page.and_then(|page| page.settings.as_ref());
    let fingerprint = view.page.map_or("", |page| &page.device_fingerprint);
    let mut rows = Vec::new();
    rows.extend(view.appearance.map(|it| appearance(look, it)));
    rows.extend(lines.map(|lines| {
        switched(
            look,
            "Share Usage",
            Some("Counts and choices. Never your chats, code, or file names."),
            lines.telemetry.on,
            offer(&lines.telemetry.flip),
        )
    }));
    rows.extend(lines.map(|lines| reports(look, lines)));
    rows.extend(view.notifications.map(|it| notified(look, it)));
    let name = lines.map_or_else(String::new, |lines| lines.name.words.text.clone());
    if !name.is_empty() {
        rows.push(field(look, "Name", &name, false));
    }
    if !fingerprint.is_empty() {
        rows.push(key(look, fingerprint));
    }
    if rows.is_empty() {
        return nothing();
    }
    column([section(look, "This phone", None), group(look, PLAIN, rows)]).gap(8.0)
}

fn reports(look: &Look, lines: &SettingLines) -> El<Do> {
    switched(
        look,
        "Send Automatic Reports",
        Some("When amux catches its own bug or quits. Never your chats, code, or file names."),
        lines.auto_reports.on,
        offer(&lines.auto_reports.flip),
    )
}

fn appearance(look: &Look, view: &AppearanceView) -> El<Do> {
    let choices = view.choices.iter().map(|choice| {
        let said = match choice.appearance {
            Appearance::System => "System",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        };
        let picked = choice.appearance == view.wearing;
        (said, picked, offer(&choice.choose))
    });
    // Light, Dark, System, as people say them.
    let mut choices: Vec<_> = choices.collect();
    choices.sort_by_key(|(said, ..)| match *said {
        "Light" => 0,
        "Dark" => 1,
        _ => 2,
    });
    let pick = pills(look, "Appearance", choices);
    // The choices are heard as those of it.
    let name = words(span("Appearance", look.body, INK)).unsaid();
    let (apart, wide) = (12.0, look.grown(204.0));
    let stacks = look.stacks();
    let both = by_hand([name.lines(1), pick], move |room| {
        let name = room.natural(0);
        let tall = [room.height_at(0, name), room.height_at(1, wide)];
        if stacks || name + apart + wide > room.width {
            let tall = [tall[0], room.height_at(1, room.width)];
            room.put(0, rect(0.0, 0.0, room.width, tall[0]));
            room.put(1, rect(0.0, tall[0] + 8.0, room.width, tall[1]));
            return tall[0] + 8.0 + tall[1];
        }
        let all = tall[0].max(tall[1]);
        room.put(0, rect(0.0, (all - tall[0]) / 2.0, name, tall[0]));
        room.put(
            1,
            rect(room.width - wide, (all - tall[1]) / 2.0, wide, tall[1]),
        );
        all
    });
    both.pad_xy(16.0, 8.0)
}

fn notified(look: &Look, view: &NotificationsView) -> El<Do> {
    let value = match view.notifying == Notifying::Allowed {
        true => "On",
        false => "Off",
    };
    let whole = field(look, "Notifications", value, true);
    match offer(&view.turn_on) {
        Offer::Hidden => whole,
        turn_on => whole
            .held(HELD)
            .name(format!("Notifications, {value}"))
            .press(turn_on),
    }
}

/// The key other devices know this one by, copied by a press.
fn key(look: &Look, key: &str) -> El<Do> {
    let grouped = key
        .chars()
        .filter(|it| !it.is_whitespace())
        .collect::<Vec<_>>()
        .chunks(4)
        .map(|chunk| chunk.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ");
    let title = row([
        words(span("Fingerprint", look.body, INK)).grow(),
        row([
            mark(icons::COPY, look.grown(13.0), FAINT),
            words(span("Tap to copy", look.caption, FAINT)).lines(1),
        ])
        .gap(5.0),
    ]);
    let what = column([title, words(span(grouped.clone(), look.small_mono, MUTED))]).gap(4.0);
    line(look, nothing(), what, nothing())
        .held(HELD)
        .name(format!("Fingerprint, {grouped}"))
        .help("Copies it")
        .press(Offer::Ready(Do::Copy(key.to_owned())))
}

fn help(look: &Look, export: Option<&ExportView>) -> El<Do> {
    let goes = |icon, said: &str, does: Offer<Do>| {
        line(
            look,
            mark(icon, look.grown(LEAD), MUTED),
            words(span(said.to_owned(), look.body, INK)),
            chevron(look),
        )
        .held(HELD)
        .name(said.to_owned())
        .press(does)
    };
    let save = match look.system {
        System::Iphone => icons::SHARE,
        System::Android => icons::DOWNLOAD,
    };
    let rows = [
        goes(
            icons::MAIL,
            "Contact Support",
            Offer::Ready(Do::Open(SUPPORT.to_owned())),
        ),
        goes(icons::BUG, "Report a Problem", Offer::Ready(Do::Report)),
        maybe(export, |export| {
            goes(save, "Export Diagnostics", offer(&export.export))
        }),
    ];
    let failed = export.and_then(|export| export.failed.as_ref());
    column([
        section(look, "Help", None),
        group(look, AFTER_LEAD, rows),
        maybe(failed, |why| {
            margin([words(span(notices::not_taken(why), look.caption, REMOVED))])
        }),
        margin([words(span(
            "A report includes a screenshot and this phone’s diagnostic dump.",
            look.caption,
            FAINT,
        ))]),
    ])
    .gap(8.0)
}
