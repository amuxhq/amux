//! What a chat's agent waits to be allowed, and which saved secrets fit it.

use wire::approval_request::Wants;
use wire::shared_secret::About;
use wire::{ApprovalRequest, RequestEffect, SavedSecret, UseWebsite, WantedSecret};

use crate::kit::{ChatId, Have, Told};
use crate::secrets::once::{about, opened_by};
use crate::secrets::opens_here;

/// What one card asks: every request that waits for one site with the same
/// secrets, or a single one of another kind.
pub(crate) struct Asked<'a> {
    pub requests: Vec<&'a ApprovalRequest>,
    /// How many cards there are, of which this is the first.
    pub cards: usize,
    /// None for what this version can't show.
    pub at: Option<Site>,
    pub slots: Vec<Slot<'a>>,
    /// The saved secrets are not known yet.
    pub loading: bool,
    /// Whether a key pasted here can be saved.
    pub saves: bool,
}

/// Where keys go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Site {
    /// What a secret's websites are compared with.
    pub host: String,
    /// The host, with the port where it isn't the usual one.
    pub shown: String,
}

/// One key it takes.
pub(crate) struct Slot<'a> {
    pub wanted: &'a WantedSecret,
    /// The saved ones that fit and that this device opens.
    pub fits: Vec<Fit<'a>>,
    /// Those that fit where it opens none of them: another device does.
    pub elsewhere: Vec<Fit<'a>>,
    /// They fit by their name alone: none is saved for this site.
    pub new_site: bool,
    /// One of this name that nothing opens any more, which a new one takes
    /// the place of.
    pub lost: Option<&'a [u8]>,
}

pub(crate) struct Fit<'a> {
    pub held: &'a SavedSecret,
    pub about: About,
}

pub(crate) fn website(request: &ApprovalRequest) -> Option<&UseWebsite> {
    match request.wants.as_ref()? {
        Wants::Website(website) => Some(website),
        Wants::Run(_) => None,
    }
}

/// Whether it only reads, by its kind.
pub(crate) fn reads(website: &UseWebsite) -> bool {
    matches!(
        website.effect(),
        RequestEffect::Reads | RequestEffect::Queries
    )
}

/// The address without its scheme, cut where its path begins.
fn cut(url: &str) -> (&str, &str) {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    match rest.find(['/', '?', '#']) {
        Some(at) => rest.split_at(at),
        None => (rest, "/"),
    }
}

/// The path of an address, with what follows it.
pub(crate) fn path(url: &str) -> &str {
    cut(url).1
}

impl Site {
    pub fn of(website: &UseWebsite) -> Self {
        let port = cut(&website.url).0.rsplit_once(':').map(|(_, port)| port);
        let digits = |port: &&str| !port.is_empty() && port.bytes().all(|at| at.is_ascii_digit());
        let port = port.filter(digits).filter(|port| *port != "443");
        let host = website.host.clone();
        Self {
            shown: match port {
                Some(port) => format!("{host}:{port}"),
                None => host.clone(),
            },
            host,
        }
    }
}

/// What the agent's row says it waits for.
pub(crate) fn waiting<'a>(chat: &ChatId, told: &'a Told) -> &'a [ApprovalRequest] {
    let agent = told
        .fleet_so_far(&chat.profile)
        .and_then(|fleet| fleet.agent(&chat.agent));
    let asked = agent.and_then(|agent| agent.approvals.as_ref());
    asked.map_or(&[], |asked| &asked.waiting)
}

/// What the secrets it takes are called, whatever order it has them in.
fn names(request: &ApprovalRequest) -> Vec<String> {
    let mut names: Vec<_> = (request.secrets.iter())
        .map(|one| one.name.to_lowercase())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// The requests each card is about. Those for one site are on the card of the
/// oldest of them.
fn cards(waiting: &[ApprovalRequest]) -> Vec<Vec<&ApprovalRequest>> {
    let mut cards: Vec<Vec<&ApprovalRequest>> = Vec::new();
    for one in waiting {
        let with = |card: &&mut Vec<&ApprovalRequest>| {
            let (Some(this), Some(that)) = (website(one), website(card[0])) else {
                return false;
            };
            Site::of(this) == Site::of(that) && names(one) == names(card[0])
        };
        match cards.iter_mut().find(with) {
            Some(card) => card.push(one),
            None => cards.push(vec![one]),
        }
    }
    cards
}

/// Whether one name is the other with something more said: "Hetzner" and
/// "Hetzner, full access".
fn alike(one: &str, other: &str) -> bool {
    let parts = |name: &str| -> Vec<String> {
        let parts = name.split(|letter: char| !letter.is_alphanumeric());
        let parts = parts.filter(|part| !part.is_empty());
        parts.map(str::to_lowercase).collect()
    };
    let (one, other) = (parts(one), parts(other));
    let within = |some: &[String], all: &[String]| {
        !some.is_empty() && some.iter().all(|part| all.contains(part))
    };
    within(&one, &other) || within(&other, &one)
}

impl<'a> Asked<'a> {
    /// What the card in front asks. `guards` is whether this app can keep
    /// vaults on its device.
    pub fn first(chat: &ChatId, guards: bool, told: &'a Told) -> Option<Self> {
        let mut cards = cards(waiting(chat, told));
        if cards.is_empty() {
            return None;
        }
        let count = cards.len();
        let requests = cards.swap_remove(0);
        let at = website(requests[0]).map(Site::of);
        let secrets = told.secrets(&chat.profile);
        let loading = matches!(secrets, Have::Off | Have::Loading);
        let said = secrets.newest();
        let mut wanted: Vec<&WantedSecret> = Vec::new();
        for one in requests.iter().flat_map(|request| &request.secrets) {
            if !wanted.iter().any(|had| same(&had.name, &one.name)) {
                wanted.push(one);
            }
        }
        let several = wanted.len() > 1;
        let slot = |wanted: &'a WantedSecret| {
            let all = said.iter().flat_map(|said| &said.secrets);
            let (opened, lost): (Vec<_>, Vec<_>) = all
                .map(|held| Fit {
                    held,
                    about: about(held),
                })
                .partition(|fit| {
                    said.is_some_and(|said| opened_by(said, fit.held).next().is_some())
                });
            let lost = lost.iter().find(|fit| same(&fit.about.name, &wanted.name));
            let lost = lost.map(|fit| &*fit.held.id);
            let site = at.as_ref().map_or("", |at| &at.host);
            let is_for = |fit: &Fit<'_>| fit.about.websites.iter().any(|one| one == site);
            let named = |fit: &Fit<'_>| alike(&fit.about.name, &wanted.name);
            let (here, others): (Vec<_>, Vec<_>) = opened.into_iter().partition(is_for);
            // Two keys for one site are told apart by their names alone.
            let here: Vec<_> = (here.into_iter())
                .filter(|fit| !several || named(fit))
                .collect();
            let new_site = here.is_empty();
            let fits = match new_site {
                true => others.into_iter().filter(named).collect(),
                false => here,
            };
            let new_site = new_site && !fits.is_empty();
            let opens = |fit: &Fit<'_>| guards && opens_here(&chat.profile, &fit.held.id, told);
            let (mut fits, elsewhere): (Vec<_>, Vec<_>) = fits.into_iter().partition(opens);
            fits.sort_by_cached_key(|fit| fit.about.name.to_lowercase());
            Slot {
                wanted,
                elsewhere: match fits.is_empty() {
                    true => elsewhere,
                    false => Vec::new(),
                },
                fits,
                new_site,
                lost,
            }
        };
        let slots = match at {
            Some(_) => wanted.into_iter().map(slot).collect(),
            None => Vec::new(),
        };
        Some(Self {
            requests,
            cards: count,
            at,
            slots,
            loading,
            saves: said.is_some_and(|said| said.save_to.is_some() || guards),
        })
    }

    /// Names the card. One more request makes it another, so that nothing
    /// done to it allows what was not on it.
    pub fn key(&self) -> String {
        let ids = self.requests.iter().map(|one| {
            let id = one.request_id.iter().map(|byte| format!("{byte:02x}"));
            id.collect::<String>()
        });
        format!("{KEY}{}", ids.collect::<Vec<_>>().join("+"))
    }

    pub fn websites(&self) -> impl Iterator<Item = (&'a ApprovalRequest, &'a UseWebsite)> {
        let each = self.requests.iter();
        each.filter_map(|request| Some((*request, website(request)?)))
    }

    pub fn new_site(&self) -> bool {
        self.slots.iter().any(|slot| slot.new_site)
    }
}

const KEY: &str = "key:";

/// Whether `ask` names such a card.
pub(crate) fn is_one(ask: &str) -> bool {
    ask.starts_with(KEY)
}

pub(crate) fn same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

impl Slot<'_> {
    /// A key is pasted for it.
    pub fn pastes(&self) -> bool {
        self.fits.is_empty()
    }

    /// The one that is picked unless the person picks another: the only one
    /// there is, or the only one of exactly this name.
    pub fn likely(&self) -> Option<&Fit<'_>> {
        if let [only] = &self.fits[..] {
            return Some(only);
        }
        let mut named = self.fits.iter();
        let mut named = named
            .by_ref()
            .filter(|fit| same(&fit.about.name, &self.wanted.name));
        named.next().filter(|_| named.next().is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(url: &str) -> UseWebsite {
        UseWebsite {
            host: "api.hetzner.cloud".to_owned(),
            url: url.to_owned(),
            ..UseWebsite::default()
        }
    }

    #[test]
    fn a_site_says_its_port_where_that_is_not_the_usual_one() {
        for (url, shown, rest) in [
            ("https://api.hetzner.cloud", "api.hetzner.cloud", "/"),
            (
                "https://api.hetzner.cloud:443/v1?a=1:2",
                "api.hetzner.cloud",
                "/v1?a=1:2",
            ),
            (
                "https://api.hetzner.cloud:8443?a",
                "api.hetzner.cloud:8443",
                "?a",
            ),
        ] {
            assert_eq!(Site::of(&at(url)).shown, shown);
            assert_eq!(path(url), rest);
        }
    }

    #[test]
    fn names_are_alike_where_one_only_says_more() {
        assert!(alike("Hetzner", "hetzner, full access"));
        assert!(alike("Stripe live key", "Stripe"));
        assert!(!alike("Stripe test", "Stripe live"));
        assert!(!alike("", "Stripe"));
        assert!(!alike("Hetz", "Hetzner"));
    }

    #[test]
    fn what_waits_for_one_site_with_one_secret_is_one_card() {
        let request = |id: u8, url: &str, name: &str| ApprovalRequest {
            request_id: vec![id],
            wants: Some(Wants::Website(at(url))),
            secrets: vec![WantedSecret {
                name: name.to_owned(),
                ..WantedSecret::default()
            }],
            ..ApprovalRequest::default()
        };
        let waiting = [
            request(1, "https://api.hetzner.cloud/a", "Hetzner"),
            request(2, "https://api.hetzner.cloud:8443/a", "Hetzner"),
            request(3, "https://api.hetzner.cloud/b", "hetzner"),
            request(4, "https://api.hetzner.cloud/b", "Hetzner DNS"),
        ];
        let ids = |card: Vec<&ApprovalRequest>| -> Vec<u8> {
            card.iter().map(|one| one.request_id[0]).collect()
        };
        let cards: Vec<_> = cards(&waiting).into_iter().map(ids).collect();
        assert_eq!(cards, [vec![1, 3], vec![2], vec![4]]);
    }
}
