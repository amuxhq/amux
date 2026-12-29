//! The companies sandboxes can run at: what each is called, the word a
//! command takes for it, and the pages of its site a person is sent to. This
//! is the one list, in the order a person is shown them. How a company
//! behaves is its adapter's to say, and what is said of it the apps'.

use crate::SandboxProviderKind as Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cloud {
    pub kind: Kind,
    /// What a person types for it in a command.
    pub word: &'static str,
    /// What its machines go by, as the company writes it.
    pub name: &'static str,
    /// Whom they pay.
    pub company: &'static str,
    /// Where they make a key.
    pub key_page: &'static str,
    pub billing_page: &'static str,
    pub status_page: &'static str,
}

pub static CLOUDS: [Cloud; 3] = [
    Cloud {
        kind: Kind::Sprites,
        word: "sprites",
        name: "Fly Sprites",
        company: "Fly",
        key_page: "https://fly.io/dashboard/personal/sprites/tokens",
        billing_page: "https://fly.io/dashboard/personal/billing",
        status_page: "https://status.flyio.net",
    },
    Cloud {
        kind: Kind::E2b,
        word: "e2b",
        name: "E2B",
        company: "E2B",
        key_page: "https://console.e2b.dev/?tab=keys",
        billing_page: "https://console.e2b.dev/?tab=billing",
        status_page: "https://status.e2b.dev",
    },
    Cloud {
        kind: Kind::Boat,
        word: "boat",
        name: "boat",
        company: "boat",
        // Its narrowest kind of key, "ci", is enough: it deletes only what it
        // made.
        key_page: "https://boat.dev/dashboard?tab=api-keys",
        billing_page: "https://boat.dev/dashboard?tab=billing",
        status_page: "https://status.boat.dev",
    },
];

/// The company that kind of provider is; none for a person's own computer.
pub fn cloud(kind: Kind) -> Option<&'static Cloud> {
    CLOUDS.iter().find(|cloud| cloud.kind == kind)
}

/// The one a person means by `word` in a command: the word it takes, or its
/// name.
pub fn typed(word: &str) -> Option<&'static Cloud> {
    let is = |name: &str| name.eq_ignore_ascii_case(word);
    CLOUDS.iter().find(|cloud| is(cloud.word) || is(cloud.name))
}
