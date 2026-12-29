//! What is asked about an account, on a sheet or over everything, and the
//! list of accounts to switch between.

use app_core::accounts::{
    AccountsView, DeletionFailure, LeavingQuestion, OfferFailure, SignInOfferView,
};
use app_core::{FieldId, Offer as Offered};
use app_phone::{PhoneIntent, PhonePage, PhoneScreen};
use gui::el::{El, Offer, column, hosted, mark, maybe, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::look::SEMIBOLD;
use ui_parts::said::{device, offer};
use ui_parts::{icons, notices};

use crate::FromApp;
use crate::controls::{Tone, button, buttons};
use crate::does::Do;
use crate::fields::{Written, number};
use crate::look::*;
use crate::rows::*;
use crate::settings::{one, signing_in};

/// The fields of what is asked.
pub fn written(question: &LeavingQuestion) -> Vec<Written> {
    let LeavingQuestion::Delete { typed, .. } = question else {
        return Vec::new();
    };
    let field = FieldId::AccountEmail;
    vec![Written::new(field, typed.clone(), "Your email")]
}

/// Asked before an account is taken off the phone, or deleted.
pub fn leaving(question: &LeavingQuestion, app: &FromApp) -> El<Do> {
    let look = app.look;
    let title = |said: String| words(span(said, look.title, INK)).role(Role::Heading);
    let quiet = |said: String| words(span(said, look.body, MUTED));
    let strong = |said: &str| words(span(said.to_owned(), look.body.weight(SEMIBOLD), INK));
    let (content, foot) = match question {
        LeavingQuestion::Remove {
            email,
            remove,
            cancel,
            ..
        } => (
            vec![
                title(format!("Remove {email} from this phone?")),
                quiet(
                    "Your amux.sh account, its subscription, and your agents and files on your \
                     devices stay as they are. This phone signs out and forgets the devices it \
                     paired for this account."
                        .to_owned(),
                ),
            ],
            vec![buttons(
                look,
                vec![
                    button(look, "Cancel", Tone::Beside, offer(cancel)),
                    button(look, "Remove", Tone::Undoes, offer(remove)),
                ],
            )],
        ),
        LeavingQuestion::Delete {
            failed,
            delete,
            cancel,
            ..
        } => {
            let deleting = matches!(delete, Offered::Disabled(app_core::Why::Working));
            let consequence = |icon, ink, said: &str| {
                gui::el::row([
                    mark(icon, look.grown(16.0), ink).stiff(),
                    words(span(said.to_owned(), look.body, MUTED)).grow(),
                ])
                .gap(10.0)
            };
            let why_not = failed.as_ref().map(|failed| {
                let why = match failed {
                    DeletionFailure::Refused(said) => said.clone(),
                    DeletionFailure::CouldNotTell => {
                        "No answer came, so the account may have been deleted.".to_owned()
                    }
                    DeletionFailure::Unrecognised => "That isn’t the account’s email.".to_owned(),
                };
                column([strong("Nothing was deleted"), quiet(why)]).gap(4.0)
            });
            let typed = hosted(number(&FieldId::AccountEmail))
                .least(0.0, look.grown(30.0))
                .most_height(look.grown(44.0));
            let typed = column([typed])
                .pad_xy(12.0, 8.0)
                .border(1.0, LINE)
                .round(CONTROL);
            (
                vec![
                    title("Delete this account?".to_owned()),
                    consequence(
                        icons::CHECK,
                        MUTED,
                        "Your agents and files stay on your devices.",
                    ),
                    consequence(icons::X, REMOVED, "This phone can no longer reach them."),
                    maybe(why_not, |why_not| why_not),
                    words(span("Type your email to confirm", look.caption, FAINT)),
                    typed,
                ],
                vec![buttons(
                    look,
                    vec![
                        button(look, "Cancel", Tone::Beside, offer(cancel)),
                        button(
                            look,
                            if deleting { "Deleting…" } else { "Delete" },
                            Tone::Destroys,
                            offer(delete),
                        ),
                    ],
                )],
            )
        }
        LeavingQuestion::Renews {
            at, stop, cancel, ..
        } => {
            let place = notices::seller(*at);
            (
                vec![
                    title("Delete this account?".to_owned()),
                    strong("Cancel renewal first"),
                    quiet(format!(
                        "Cancel renewal through {place}, then return to delete this account."
                    )),
                ],
                vec![
                    button(
                        look,
                        &format!("Cancel Renewal in {place}"),
                        Tone::First,
                        offer(stop),
                    ),
                    button(look, "Not Now", Tone::Beside, offer(cancel)),
                ],
            )
        }
    };
    asking(app, "leaving", content, foot)
}

/// An account one device offers another, over everything.
pub fn offered(offer_of: &SignInOfferView, app: &FromApp) -> El<Do> {
    let look = app.look;
    let (title, detail, failed, accept, decline) = match offer_of {
        SignInOfferView::Received {
            device_name,
            email,
            failed,
            accept,
            decline,
            ..
        } => {
            let name = device(device_name);
            let failed = failed.as_ref().map(|why| match why {
                OfferFailure::OutOfReach if !device_name.is_empty() => {
                    notices::offer_failure(why, name)
                }
                OfferFailure::OutOfReach => {
                    "That device is offline. Open amux on it, then try again.".to_owned()
                }
                OfferFailure::Other(taken) => notices::not_taken(taken),
            });
            (
                format!("Sign in as {email}?"),
                format!(
                    "{name} offers its account, so with Pro this phone can reach it through the \
                     relay."
                ),
                failed,
                accept,
                decline,
            )
        }
        SignInOfferView::MayMake {
            device_name,
            email,
            make,
            not_now,
            ..
        } => {
            let name = device(device_name);
            (
                format!("Sign in {name} as {email} too?"),
                format!("Then with Pro this phone can reach {name} through the relay."),
                None,
                make,
                not_now,
            )
        }
    };
    let working = matches!(accept, Offered::Disabled(app_core::Why::Working));
    let content = vec![
        words(span(title, look.title, INK)).role(Role::Heading),
        words(span(detail, look.body, MUTED)),
        maybe(failed, |failed| words(span(failed, look.detail, REMOVED))),
    ];
    let first = match working {
        true => waiting(look, "Signing in…"),
        false => button(look, "Sign In", Tone::First, offer(accept)),
    };
    let not_now = match working {
        true => Offer::Off(String::new()),
        false => offer(decline),
    };
    let foot = vec![first, button(look, "Not Now", Tone::Beside, not_now)];
    asking(app, "account offer", content, foot)
}

/// The way to the page about sandboxes, where the app's daemon runs any.
pub fn to_sandboxes(screen: &PhoneScreen) -> Offer<Do> {
    match screen.pages.sandboxes_around.offered {
        true => Offer::Ready(PhoneIntent::Open(PhonePage::Sandboxes).into()),
        false => Offer::Hidden,
    }
}

/// The way to the page about secrets, where the app's daemon keeps any.
pub fn to_secrets(screen: &PhoneScreen) -> Offer<Do> {
    match screen.pages.secrets_offered {
        true => Offer::Ready(PhoneIntent::Open(PhonePage::Secrets).into()),
        false => Offer::Hidden,
    }
}

/// The accounts, on their sheet: switch between them, add one, and the way to
/// what sandboxes run on, to what they used and to settings.
pub fn switcher(accounts: &AccountsView, screen: &PhoneScreen, app: &FromApp) -> El<Do> {
    let look = app.look;
    let named = accounts
        .accounts
        .iter()
        .filter(|line| line.standing != app_core::accounts::Standing::NoAccount);
    let mut rows: Vec<_> = named.map(|line| one(look, line)).collect();
    let goes = |icon, said: &str, ink, does: Offer<Do>| match does {
        Offer::Hidden => gui::el::nothing(),
        does => action(look, Some(icon), said, ink)
            .held(HELD)
            .name(said.to_owned())
            .press(does),
    };
    if accounts.accounts.iter().any(|line| line.signing_in) {
        rows.push(signing_in(look));
    }
    let add = match rows.is_empty() {
        true => "Sign In",
        false => "Add Account",
    };
    rows.push(goes(icons::PLUS, add, ACCENT, offer(&accounts.add)));
    let usage = Offer::Ready(Do::Core(PhoneIntent::Open(PhonePage::Usage)));
    let settings = match &screen.frame.offers.settings {
        app_core::kit::Offer::Ready(go) => Offer::Ready(Do::Core(go.clone())),
        _ => Offer::Hidden,
    };
    let elsewhere = [
        goes(icons::SANDBOX, "Sandboxes", INK, to_sandboxes(screen)),
        goes(icons::SECRETS, "Secrets", INK, to_secrets(screen)),
        goes(icons::USAGE, "Usage", INK, usage),
        goes(icons::SETTINGS, "Settings", INK, settings),
    ];
    let parts = [group(look, PLAIN, rows), group(look, AFTER_LEAD, elsewhere)];
    page(app, "accounts", parts)
}
