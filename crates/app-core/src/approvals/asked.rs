//! What a chat's agent waits to be allowed, and which saved secrets there are.

use wire::approval_request::Wants;
use wire::{ApprovalRequest, RequestEffect, RunCommand, SavedSecret, UseWebsite, WantedSecret};

use super::words;
use crate::AgentKey;
use crate::kit::{ChatId, Have, ProfileId, Told};
use crate::secrets::once::{About, about, allow_it, opened_by};
use crate::secrets::opens_here;

/// What one card asks: every request that waits for one site with the same
/// secrets, or a single command.
pub(crate) struct Asked<'a> {
    pub requests: Vec<&'a ApprovalRequest>,
    /// How many cards there are, of which this is the first.
    pub cards: usize,
    /// None for what this version can't show.
    pub to: Option<To<'a>>,
    pub slots: Vec<Slot<'a>>,
    /// The saved secrets are not known yet.
    pub loading: bool,
    /// Whether a key pasted here can be saved.
    pub saves: bool,
    /// What each saved secret is called, by its id.
    names: Vec<(&'a [u8], String)>,
}

/// What gets the keys.
pub(crate) enum To<'a> {
    Site(Site),
    Command(&'a RunCommand),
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
    /// Every saved one that this device opens.
    pub here: Vec<Saved<'a>>,
    /// How many of those, which come first, are of the name that is asked
    /// for. None where a new one is.
    pub named: usize,
    /// Those of the name that only another device opens.
    pub elsewhere: Vec<Saved<'a>>,
    /// The one of the name that nothing opens any more, which a new one takes
    /// the place of.
    pub lost: Option<&'a [u8]>,
}

pub(crate) struct Saved<'a> {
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

/// What the agent's row says it waits for, or what a command in a terminal
/// does where `chat` stands for that.
pub(crate) fn waiting<'a>(chat: &ChatId, told: &'a Told) -> &'a [ApprovalRequest] {
    let agent = told
        .fleet_so_far(&chat.profile)
        .and_then(|fleet| fleet.agent(&chat.agent));
    match agent {
        Some(agent) => agent.approvals.as_ref().map_or(&[], |asked| &asked.waiting),
        None => typed(chat, told).map_or(&[], |(_, request)| std::slice::from_ref(request)),
    }
}

/// Every request of a command in a terminal of the profile's devices, oldest
/// first. Each stands in a chat's place: with its own id for the agent's, that
/// it is answered and written on as an agent's is.
pub(crate) fn all_typed(profile: &ProfileId, told: &Told) -> Vec<ChatId> {
    let hosts = told.fleet_so_far(profile).into_iter();
    let hosts = hosts.flat_map(|fleet| fleet.hosts());
    let mut all: Vec<_> = hosts
        .flat_map(|host| host.approvals.iter().map(move |one| (host, one)))
        .collect();
    all.sort_by_key(|(_, one)| one.asked_at_ms);
    let place = |(host, one): (&wire::HostEntry, &ApprovalRequest)| ChatId {
        profile: profile.clone(),
        agent: AgentKey {
            host: host.host_id().to_vec(),
            agent: one.request_id.clone(),
        },
    };
    all.into_iter().map(place).collect()
}

/// A command in a terminal that waits for a key, for a person who sees nothing
/// of amux.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedNotice {
    /// What stands for it, in the profile it asks.
    pub place: ChatId,
    pub title: String,
    /// What it runs, with the profile where that isn't the one in front.
    pub line: String,
}

/// Those of one profile, oldest first; none before its devices are known.
pub(crate) fn typed_notices(
    profile: &ProfileId,
    other_profile: Option<&str>,
    told: &Told,
) -> Option<Vec<TypedNotice>> {
    told.fleet(profile).newest()?;
    let notice = |place: ChatId| {
        let (device, request) = typed(&place, told)?;
        let names: Vec<_> = names(request).into_iter().map(str::to_owned).collect();
        let title = words::typed_needs(&device, &names);
        let command = match request.wants.as_ref()? {
            Wants::Run(run) => words::command(run),
            Wants::Website(_) => return None,
        };
        let line = match other_profile {
            Some(profile) => format!("{command} · {profile}"),
            None => command,
        };
        Some(TypedNotice { place, title, line })
    };
    let all = all_typed(profile, told).into_iter();
    Some(all.filter_map(notice).collect())
}

/// The request that `place` stands for, with the name of its device; none for
/// a chat.
pub(crate) fn typed<'a>(place: &ChatId, told: &'a Told) -> Option<(String, &'a ApprovalRequest)> {
    let fleet = told.fleet_so_far(&place.profile)?;
    let host = fleet.host(&place.agent.host)?;
    let mut asked = host.approvals.iter();
    let request = asked.find(|one| one.request_id == place.agent.agent)?;
    Some((fleet.device_name(host), request))
}

/// Where the command typed at `place` can be allowed, in words.
pub(crate) fn allowed_elsewhere(place: &ChatId, told: &Told) -> Option<Vec<String>> {
    let (_, request) = typed(place, told)?;
    let said = told.secrets(&place.profile).newest();
    Some(allow_it(said, &names(request)))
}

/// The secrets it asks for, each once.
fn names(request: &ApprovalRequest) -> Vec<&str> {
    let mut names: Vec<&str> = Vec::new();
    for one in &request.secrets {
        if !names.contains(&&*one.name) {
            names.push(&one.name);
        }
    }
    names
}

/// Whether they ask for one secret: the saved one of a name, or a new one that
/// is called the same.
pub(crate) fn alike(one: &WantedSecret, other: &WantedSecret) -> bool {
    one.name.eq_ignore_ascii_case(&other.name) && one.new.is_some() == other.new.is_some()
}

/// Which secrets it takes, whatever order it has them in.
fn which(request: &ApprovalRequest) -> Vec<(String, bool)> {
    let each = request.secrets.iter();
    let each = each.map(|one| (one.name.to_ascii_lowercase(), one.new.is_some()));
    let mut which: Vec<_> = each.collect();
    which.sort_unstable();
    which.dedup();
    which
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
            Site::of(this) == Site::of(that) && which(one) == which(card[0])
        };
        match cards.iter_mut().find(with) {
            Some(card) => card.push(one),
            None => cards.push(vec![one]),
        }
    }
    cards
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
        let to = requests[0].wants.as_ref().map(|wants| match wants {
            Wants::Website(website) => To::Site(Site::of(website)),
            Wants::Run(command) => To::Command(command),
        });
        let secrets = told.secrets(&chat.profile);
        let loading = matches!(secrets, Have::Off | Have::Loading);
        let said = secrets.newest();
        let mut wanted: Vec<&WantedSecret> = Vec::new();
        for one in requests.iter().flat_map(|request| &request.secrets) {
            if !wanted.iter().any(|had| alike(had, one)) {
                wanted.push(one);
            }
        }
        let slot = |wanted: &'a WantedSecret| {
            let all = said.iter().flat_map(|said| &said.secrets);
            let mut all: Vec<_> = all
                .map(|held| Saved {
                    held,
                    about: about(held),
                })
                .filter(|one| !one.about.name.is_empty())
                .collect();
            all.sort_by_cached_key(|one| one.about.name.to_lowercase());
            let named = |one: &Saved<'_>| {
                wanted.new.is_none() && one.about.name.eq_ignore_ascii_case(&wanted.name)
            };
            let opens = |one: &Saved<'_>| guards && opens_here(&chat.profile, &one.held.id, told);
            let (mut here, others): (Vec<_>, Vec<_>) = all.into_iter().partition(opens);
            here.sort_by_key(|one| !named(one));
            let is_opened = |one: &Saved<'_>| {
                said.is_some_and(|said| opened_by(said, one.held).next().is_some())
            };
            let (elsewhere, lost): (Vec<_>, Vec<_>) =
                others.into_iter().filter(named).partition(is_opened);
            Slot {
                wanted,
                named: here.iter().filter(|one| named(one)).count(),
                here,
                elsewhere,
                lost: lost.first().map(|one| &*one.held.id),
            }
        };
        let slots = match to {
            Some(_) => wanted.into_iter().map(slot).collect(),
            None => Vec::new(),
        };
        Some(Self {
            requests,
            cards: count,
            to,
            slots,
            loading,
            saves: said.is_some_and(|said| said.save_to.is_some() || guards),
            names: (said.iter().flat_map(|said| &said.secrets))
                .map(|held| (&*held.id, about(held).name))
                .collect(),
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

    pub fn site(&self) -> Option<&Site> {
        match &self.to {
            Some(To::Site(site)) => Some(site),
            _ => None,
        }
    }

    pub fn command(&self) -> Option<&'a RunCommand> {
        match self.to {
            Some(To::Command(command)) => Some(command),
            _ => None,
        }
    }

    pub fn websites(&self) -> impl Iterator<Item = (&'a ApprovalRequest, &'a UseWebsite)> {
        let each = self.requests.iter();
        each.filter_map(|request| Some((*request, website(request)?)))
    }

    /// Whether a saved secret is called this already, but for the one of
    /// `slot` that a new one takes the place of.
    pub fn is_taken(&self, name: &str, slot: &Slot<'_>) -> bool {
        let others = self.names.iter().filter(|(id, _)| Some(*id) != slot.lost);
        others
            .into_iter()
            .any(|(_, taken)| taken.eq_ignore_ascii_case(name))
    }
}

const KEY: &str = "key:";

/// Whether `ask` names such a card.
pub(crate) fn is_one(ask: &str) -> bool {
    ask.starts_with(KEY)
}

impl Saved<'_> {
    pub fn is_for(&self, site: &Site) -> bool {
        self.about.websites.contains(&site.host)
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
        let mut as_new = request(5, "https://api.hetzner.cloud/b", "Hetzner");
        as_new.secrets[0].new = Some(wire::NewSecret::default());
        let waiting = [
            request(1, "https://api.hetzner.cloud/a", "Hetzner"),
            request(2, "https://api.hetzner.cloud:8443/a", "Hetzner"),
            request(3, "https://api.hetzner.cloud/b", "Hetzner"),
            request(4, "https://api.hetzner.cloud/b", "hetzner"),
            request(6, "https://api.hetzner.cloud/b", "Sentry"),
            as_new,
        ];
        let ids = |card: Vec<&ApprovalRequest>| -> Vec<u8> {
            card.iter().map(|one| one.request_id[0]).collect()
        };
        let cards: Vec<_> = cards(&waiting).into_iter().map(ids).collect();
        assert_eq!(cards, [vec![1, 3, 4], vec![2], vec![6], vec![5]]);
    }
}
