//! Which repository a new sandbox is of: one that had a sandbox or that one of
//! the person's devices has, one of theirs on GitHub, or any other that is
//! typed.

use std::collections::BTreeMap;

use super::place::clones;
use super::view::act;
use super::{NewAgent, NewAgentAct};
use crate::kit::{Asked, Cx, Field, Given, ProfileId, Told};
use crate::sandboxes::{Known, Sandboxes, SandboxesAct, words};
use crate::{Button, Offer};

/// How many GitHub names at once. With fewer there are no others to ask for.
const WHOLE: usize = 100;
/// The host an `owner/name` is on.
const GITHUB: &str = "github.com";

/// The repository chosen, and the list of others.
#[derive(Clone, Debug, PartialEq)]
pub struct RepositoriesView {
    pub open: bool,
    /// Opens the list, or closes it.
    pub turn: Offer,
    pub search: Given,
    /// What Return does in the search: takes the first that is found, else
    /// what is typed.
    pub enter: Offer,
    /// Those that had a sandbox, or that a device of the person's has.
    pub yours: Vec<RepositoryChoice>,
    /// The others GitHub names.
    pub on_github: Vec<RepositoryChoice>,
    /// What is typed, where nothing listed is called that. It comes last.
    pub typed: Option<RepositoryChoice>,
    /// Said while more may come.
    pub looking: Option<String>,
    /// Why those on GitHub are not listed. One can be typed all the same.
    pub said: Option<String>,
    pub sign_in: Option<Button>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RepositoryChoice {
    pub address: String,
    pub name: String,
    pub detail: Option<String>,
    pub mark: Option<crate::Repository>,
    pub chosen: bool,
    pub pick: Offer,
}

/// The list while it is open.
#[derive(Debug, Default)]
pub(super) struct ChoosingRepository {
    search: Field,
    asked: Option<Asked<wire::ListGitHubRepositoriesResponse>>,
    /// What was last asked for.
    of: Option<String>,
    found: Option<wire::ListGitHubRepositoriesResponse>,
    failed: bool,
}

impl ChoosingRepository {
    fn needle(&self) -> String {
        self.search.words().text.trim().to_lowercase()
    }

    /// GitHub has more than it named, so what is looked for may be among those.
    fn has_more(&self) -> bool {
        let found = self.found.as_ref();
        found.is_some_and(|found| found.repositories.len() >= WHOLE)
    }

    fn settle(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let known = Known::of(profile, cx.told());
        let signed_in = known.is_some_and(|known| is_on_github(known));
        if !signed_in {
            *self = Self {
                search: std::mem::take(&mut self.search),
                ..Self::default()
            };
            return;
        }
        if let Some(answer) = cx.landed(&mut self.asked) {
            self.failed = answer.is_err();
            self.found = answer.ok().or(self.found.take());
        }
        let needle = self.needle();
        let asks = match &self.of {
            None => true,
            Some(of) => *of != needle && (self.has_more() || !of.is_empty()),
        };
        // One at a time: what is typed meanwhile is asked for after it.
        if self.asked.is_none() && asks {
            let list = wire::ListGitHubRepositoriesRequest {
                query: needle.clone(),
            };
            self.asked = Some(cx.profile(profile).ask(list));
            self.of = Some(needle);
        }
    }
}

fn is_on_github(known: Known<'_>) -> bool {
    NewAgent::signed_in(known, words::GITHUB) == Some(true)
}

/// The address a person means: `acme/shop`, or where any other is cloned from.
fn typed(text: &str) -> Option<String> {
    let text = text.trim();
    let bare = text.split_once("://").map_or(text, |(_, rest)| rest);
    let bare = bare.rsplit_once('@').map_or(bare, |(_, rest)| rest);
    let bare = bare.trim_end_matches('/');
    let bare = bare.strip_suffix(".git").unwrap_or(bare);
    let is_plain = |letter: char| letter.is_alphanumeric() || "-_./~".contains(letter);
    let address = match bare.split_once(':') {
        Some((host, path)) => format!("{host}/{path}"),
        None => bare.to_owned(),
    };
    let parts: Vec<_> = address.split('/').collect();
    if !address.chars().all(is_plain) || parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    let address = match parts[..] {
        // Nobody on GitHub has a dot in their name, and every host has.
        [owner, _] if !owner.contains('.') => format!("{GITHUB}/{address}"),
        _ => address,
    };
    let is_there = clones(&address);
    let (host, path) = address.split_once('/')?;
    let host = host.to_lowercase();
    // GitHub takes any case for a name, and it is one repository.
    let path = match host == GITHUB {
        true => path.to_lowercase(),
        false => path.to_owned(),
    };
    is_there.then(|| format!("{host}/{path}"))
}

fn without_host(address: &str) -> &str {
    address.split_once('/').map_or(address, |(_, rest)| rest)
}

impl NewAgent {
    /// Every repository the person's sandboxes or devices have.
    pub(super) fn repositories(&self, profile: &ProfileId, told: &Told) -> Vec<String> {
        let had = Known::of(profile, told).into_iter();
        let had = had.flat_map(|known| known.said.repositories.iter().map(|at| &at.address));
        let devices = super::rules::devices(profile, told).into_iter();
        let folders = devices.flat_map(|host| &host.folders);
        let remotes = folders.filter_map(|at| at.checkout.as_ref()?.remote.as_ref());
        let mut all: Vec<String> = had
            .chain(remotes.filter(|at| clones(at)))
            .cloned()
            .collect();
        all.sort_by_key(|at| (words::repository(at).to_lowercase(), at.clone()));
        all.dedup();
        all
    }

    pub(super) fn choose_repository(&mut self, on: bool) {
        self.choosing_repository = on.then(ChoosingRepository::default);
    }

    pub(super) fn look_for_repository(&mut self, edit: crate::kit::Edit) {
        if let Some(choosing) = &mut self.choosing_repository {
            choosing.search.edit(edit);
        }
    }

    pub(super) fn settle_repositories(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if let Some(choosing) = &mut self.choosing_repository {
            choosing.settle(profile, cx);
        }
    }

    pub(super) fn repositories_view(
        &self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        told: &Told,
    ) -> RepositoriesView {
        let of = |does| Offer::Ready(act(profile, does));
        let shut = ChoosingRepository::default();
        let choosing = self.choosing_repository.as_ref().unwrap_or(&shut);
        let open = self.choosing_repository.is_some();
        let chosen = self.repository(profile, told);
        let needle = choosing.needle();
        let holds = |address: &str| address.to_lowercase().contains(&needle);
        let row = |address: &str, name: String, detail: Option<String>| RepositoryChoice {
            name,
            detail,
            mark: crate::Repository::of(Some(address), ""),
            chosen: chosen.as_deref() == Some(address),
            pick: of(NewAgentAct::Repository(address.to_owned())),
            address: address.to_owned(),
        };
        let had = self.repositories(profile, told);
        let mut names: BTreeMap<&str, usize> = BTreeMap::new();
        for address in &had {
            *names.entry(words::repository(address)).or_default() += 1;
        }
        // Two of one name are told apart by whose they are.
        let whose = |address: &str| {
            let several = names.get(words::repository(address)) > Some(&1);
            several.then(|| without_host(address).to_owned())
        };
        let yours: Vec<_> = (had.iter())
            .filter(|address| holds(address))
            .map(|address| {
                row(
                    address,
                    words::repository(address).to_owned(),
                    whose(address),
                )
            })
            .collect();
        let now = jiff::Zoned::now();
        let found = choosing.found.iter().flat_map(|found| &found.repositories);
        let on_github: Vec<_> = found
            .filter(|one| holds(&one.address) && !had.contains(&one.address))
            .map(|one| {
                let pushed = one.pushed_at_ms.map(|at| words::pushed(at, &now));
                row(&one.address, without_host(&one.address).to_owned(), pushed)
            })
            .collect();
        let named = typed(&choosing.search.words().text).filter(|address| {
            let mut listed = yours.iter().chain(&on_github);
            !listed.any(|row| row.address == *address)
        });
        let named = named.map(|address| {
            let (host, name) = address.split_once('/').unwrap_or(("", &address));
            let on = match host {
                GITHUB => "On GitHub".to_owned(),
                host => format!("On {host}"),
            };
            row(&address, name.to_owned(), Some(on))
        });
        let signed_in = Known::of(profile, told).is_some_and(is_on_github);
        use wire::GitHubTrouble::{SignIn, TooOften, Unspecified};
        let trouble = match (signed_in, choosing.failed, &choosing.found) {
            (false, ..) => Some(SignIn),
            (_, true, _) => Some(wire::GitHubTrouble::NoAnswer),
            (_, _, found) => found.as_ref().map(|found| found.trouble()),
        };
        let trouble = trouble.filter(|trouble| *trouble != Unspecified);
        let first = yours.iter().chain(&on_github).chain(&named).next();
        RepositoriesView {
            open,
            turn: of(NewAgentAct::ChoosingRepository(!open)),
            search: choosing.search.given(),
            enter: match (needle.is_empty(), first) {
                (false, Some(row)) => row.pick.clone(),
                _ => Offer::Hidden,
            },
            looking: (choosing.asked.is_some()).then(|| words::LOOKING_ON_GITHUB.to_owned()),
            said: trouble.map(|trouble| {
                let said = match trouble {
                    SignIn => words::TO_LIST_THEM,
                    TooOften => words::GITHUB_ASKED_TOO_OFTEN,
                    _ => words::GITHUB_IS_SILENT,
                };
                said.to_owned()
            }),
            sign_in: (trouble == Some(SignIn)).then(|| {
                let sign_in = SandboxesAct::SignIn(words::GITHUB.to_owned());
                sandboxes.button(profile, "Sign In", sign_in)
            }),
            yours,
            on_github,
            typed: named,
        }
    }

    /// The repository chosen, by its name.
    pub(super) fn repository_name(&self, profile: &ProfileId, told: &Told) -> Option<String> {
        let address = self.repository(profile, told)?;
        let name = words::repository(&address);
        let had = self.repositories(profile, told);
        let mut same = had.iter().filter(|at| words::repository(at) == name);
        let several = same.any(|at| *at != address);
        Some(match several {
            true => without_host(&address).to_owned(),
            false => name.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_names_a_repository() {
        for (text, meant) in [
            ("acme/shop", Some("github.com/acme/shop")),
            (" Acme/Shop/ ", Some("github.com/acme/shop")),
            ("github.com/acme/shop", Some("github.com/acme/shop")),
            (
                "https://github.com/acme/shop.git",
                Some("github.com/acme/shop"),
            ),
            ("git@github.com:acme/shop.git", Some("github.com/acme/shop")),
            ("gitlab.com/Acme/a/shop", Some("gitlab.com/Acme/a/shop")),
            ("shop", None),
            ("", None),
            ("acme/", None),
            ("gitlab.com/acme", None),
            ("../shop", None),
            ("acme/two words", None),
            ("/Users/ada/shop", None),
        ] {
            assert_eq!(typed(text).as_deref(), meant, "{text:?}");
        }
    }
}
