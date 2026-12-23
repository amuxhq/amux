//! What is said of the settings and the accounts.

use app_core::accounts::{ProfileLine, Seller, Standing};
use app_core::settings::Setting;

use super::devices::here;
use super::facts;
use super::fleet::folder;

/// The words with a capital first.
pub fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

pub fn not_changed(setting: &Setting) -> String {
    match setting {
        Setting::Name => "The name wasn’t changed".to_owned(),
        Setting::Switch(_) => "The setting wasn’t changed".to_owned(),
        Setting::Experiment(name) => format!("{} wasn’t switched", sentence(name)),
        Setting::Repository(path) => format!("{} wasn’t changed", folder(path)),
    }
}

/// "ada@example.com · Free", under an account's name.
pub fn standing(it: &ProfileLine, mac: bool) -> String {
    let standing = match it.standing {
        Standing::NoAccount => format!(
            "Not signed in. Sign in to reach {} from your phone on any network, with Pro.",
            here(mac)
        ),
        Standing::SignedOut if it.email.is_empty() => "Signed out".to_owned(),
        Standing::SignedOut => format!("Signed out of {}", it.email),
        Standing::Connecting => "Connecting…".to_owned(),
        Standing::Free => "Free".to_owned(),
        Standing::Pro => "Pro".to_owned(),
        Standing::Retrying => "Can’t reach amux’s service. Trying again…".to_owned(),
        Standing::SignInAgain => "Sign in again to stay connected".to_owned(),
        Standing::NeedsUpdate => "Update amux to stay connected".to_owned(),
    };
    // Where there is no other name, the email is the name.
    let email = match (&*it.name, it.standing) {
        ("", _) | (_, Standing::SignedOut) => String::new(),
        _ => it.email.clone(),
    };
    facts([email, standing])
}

pub fn seller(seller: Seller) -> &'static str {
    match seller {
        Seller::AppStore => "the App Store",
        Seller::GooglePlay => "Google Play",
        Seller::Web => "amux.sh",
    }
}
