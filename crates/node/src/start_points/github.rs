//! What GitHub says a repository has: its default branch, its branches with
//! those worked on last known, and its open pull requests. Everything a
//! public repository has is read without a sign-in. And whose a sign-in is.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use reqwest::{Client, RequestBuilder, StatusCode, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use wire::{GitHubRepository, StartPullRequest};

/// GitHub's own API.
pub(crate) const API: &str = "https://api.github.com";
/// How long GitHub has for each answer. The apps wait a little longer than
/// this before they stop waiting.
const WITHIN: Duration = Duration::from_secs(6);
/// How long it has for what the list can do without.
const EXTRAS_WITHIN: Duration = Duration::from_secs(4);
/// The most branches GitHub tells of at once.
const PAGE: usize = 100;
/// How many pages of a person's repositories are looked through for a name.
const PAGES: usize = 5;
/// The merge queue's own branches come and go by themselves.
const QUEUE: &str = "gh-readonly-queue/";

/// Why GitHub did not say what a repository has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trouble {
    /// It is not on GitHub.
    Elsewhere,
    Unreached,
    /// The sign-in no longer works.
    SignedOut,
    /// There is none, or it is not this sign-in's to see: GitHub does not
    /// say which.
    NotSeen,
    /// It has been asked too often.
    TooOften,
    Refused,
}

/// A repository as GitHub has it. What could not be read is empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct OnGitHub {
    pub default_branch: String,
    pub branches: Branches,
    pub pull_requests: Vec<StartPullRequest>,
    /// Why there are no pull requests here.
    pub trouble: Option<Trouble>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Branches {
    /// Each branch's commit, and when it was last pushed to, in seconds,
    /// where that was recent.
    pub there: BTreeMap<String, (String, Option<i64>)>,
    /// Those deleted lately.
    pub deleted: BTreeSet<String>,
    /// There are no others.
    pub all: bool,
}

impl Branches {
    /// Whether GitHub is known not to have it any more.
    pub fn lacks(&self, name: &str) -> bool {
        self.deleted.contains(name) || (self.all && !self.there.contains_key(name))
    }
}

// --- its answers ---------------------------------------------------------------

#[derive(Deserialize)]
struct Repository {
    default_branch: String,
}

#[derive(Deserialize)]
struct NamedBranch {
    name: String,
    commit: Commit,
}

#[derive(Deserialize)]
struct Commit {
    sha: String,
}

/// One of those a sign-in can open.
#[derive(Deserialize)]
struct Openable {
    full_name: String,
    private: bool,
    /// None for one with nothing in it.
    pushed_at: Option<jiff::Timestamp>,
}

/// Something that happened to a branch; the newest comes first.
#[derive(Deserialize)]
struct Activity {
    #[serde(rename = "ref")]
    of: String,
    activity_type: String,
    after: String,
    timestamp: jiff::Timestamp,
}

#[derive(Deserialize)]
struct Pull {
    number: u32,
    title: String,
    /// None once the account is gone.
    user: Option<User>,
    head: End,
    base: End,
}

#[derive(Deserialize)]
struct User {
    login: String,
}

/// Whose a sign-in is.
#[derive(Deserialize)]
struct Account {
    id: u64,
    login: String,
}

#[derive(Deserialize)]
struct End {
    #[serde(rename = "ref")]
    branch: String,
    /// None once somebody deleted their copy.
    repo: Option<Id>,
}

#[derive(Deserialize)]
struct Id {
    id: u64,
}

#[derive(Deserialize)]
struct Found {
    items: Vec<Counted>,
}

#[derive(Deserialize)]
struct Counted {
    number: u32,
    comments: u32,
}

/// What the list of pull requests leaves out, by number: the comments, and
/// whether checks fail.
type Extras = BTreeMap<u32, (u32, bool)>;

fn branches(named: Vec<NamedBranch>, activity: Vec<Activity>) -> Branches {
    let mut branches = Branches {
        all: named.len() < PAGE,
        ..Branches::default()
    };
    for branch in named {
        let commit = (branch.commit.sha, None);
        branches.there.insert(branch.name, commit);
    }
    let mut seen = BTreeSet::new();
    for act in activity {
        let Some(name) = act.of.strip_prefix("refs/heads/") else {
            continue;
        };
        if !seen.insert(name.to_owned()) {
            continue;
        }
        if act.activity_type == "branch_deletion" {
            branches.there.remove(name);
            branches.deleted.insert(name.to_owned());
        } else {
            let pushed = Some(act.timestamp.as_second());
            branches.there.insert(name.to_owned(), (act.after, pushed));
        }
    }
    branches.there.retain(|name, _| !name.starts_with(QUEUE));
    branches
}

fn pull_requests(pulls: Vec<Pull>, extras: &Extras) -> Vec<StartPullRequest> {
    let pulls = pulls.into_iter();
    pulls
        .map(|pull| {
            let of = |end: &End| end.repo.as_ref().map(|repo| repo.id);
            let (comments, checks_failing) = extras.get(&pull.number).copied().unwrap_or_default();
            StartPullRequest {
                number: pull.number,
                title: pull.title,
                from_outside: of(&pull.head).is_none() || of(&pull.head) != of(&pull.base),
                branch: pull.head.branch,
                comments,
                checks_failing,
                author: pull.user.map(|user| user.login).unwrap_or_default(),
            }
        })
        .collect()
}

/// The answer to [`EXTRAS`]. One it could not work out is null in its place.
fn extras(answer: &serde_json::Value) -> Extras {
    let nodes = answer["data"]["repository"]["pullRequests"]["nodes"].as_array();
    let nodes = nodes.into_iter().flatten();
    nodes
        .filter_map(|node| {
            let count = |field: &str| u32::try_from(node[field].as_u64()?).ok();
            let checks = node["statusCheckRollup"]["state"].as_str();
            let failing = matches!(checks, Some("FAILURE" | "ERROR"));
            let comments = count("totalCommentsCount").unwrap_or_default();
            Some((count("number")?, (comments, failing)))
        })
        .collect()
}

const EXTRAS: &str = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){\
    pullRequests(states:OPEN,first:30,orderBy:{field:CREATED_AT,direction:DESC}){\
    nodes{number totalCommentsCount statusCheckRollup{state}}}}}";

/// What a refusal means. GitHub refuses with 403 both what a sign-in may not
/// do and what was asked too often, and says which in a header.
fn trouble(status: StatusCode, none_left: bool) -> Trouble {
    match status {
        StatusCode::UNAUTHORIZED => Trouble::SignedOut,
        StatusCode::TOO_MANY_REQUESTS => Trouble::TooOften,
        StatusCode::FORBIDDEN if none_left => Trouble::TooOften,
        StatusCode::NOT_FOUND => Trouble::NotSeen,
        status if status.is_server_error() => Trouble::Unreached,
        _ => Trouble::Refused,
    }
}

// --- asking it -----------------------------------------------------------------

/// The owner and name of a repository on GitHub.
fn on_github(repository: &str) -> Option<(&str, &str)> {
    let (owner, name) = repository.strip_prefix("github.com/")?.split_once('/')?;
    (!owner.is_empty() && !name.is_empty() && !name.contains('/')).then_some((owner, name))
}

struct Asking {
    client: Client,
    api: Url,
    token: Option<String>,
}

impl Asking {
    fn new(api: &str, token: Option<String>) -> Result<Self, Trouble> {
        let client = tls::https().user_agent("amux").timeout(WITHIN).build();
        match (client, api.parse()) {
            (Ok(client), Ok(api)) => Ok(Self { client, api, token }),
            _ => Err(Trouble::Unreached),
        }
    }

    fn at(&self, path: &[&str], query: &[(&str, &str)]) -> Url {
        let mut url = self.api.clone();
        if let Ok(mut parts) = url.path_segments_mut() {
            parts.pop_if_empty().extend(path);
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        url
    }

    async fn answer<T: DeserializeOwned>(&self, asked: RequestBuilder) -> Result<T, Trouble> {
        let asked = asked.header("accept", "application/vnd.github+json");
        let asked = match &self.token {
            Some(token) => asked.bearer_auth(token),
            None => asked,
        };
        let lost = |error: reqwest::Error| {
            tracing::info!(error = %error.without_url(), "GitHub did not answer");
            Trouble::Unreached
        };
        let answered = asked.send().await.map_err(lost)?;
        let status = answered.status();
        if !status.is_success() {
            let left = answered.headers().get("x-ratelimit-remaining");
            let none_left = left.is_some_and(|left| left == "0");
            tracing::info!(%status, none_left, "GitHub refused");
            return Err(trouble(status, none_left));
        }
        let body = answered.bytes().await.map_err(lost)?;
        serde_json::from_slice(&body).map_err(|error| {
            tracing::warn!(%error, "GitHub answered something else than it says it does");
            Trouble::Refused
        })
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<T, Trouble> {
        self.answer(self.client.get(self.at(path, query))).await
    }

    /// What the list can do without. Checks are told of only in the API that
    /// answers nobody without a sign-in.
    async fn extras(&self, owner: &str, name: &str) -> Extras {
        let asked = async {
            if self.token.is_some() {
                let variables = serde_json::json!({ "owner": owner, "name": name });
                let query = serde_json::json!({ "query": EXTRAS, "variables": variables });
                let asked = self.client.post(self.at(&["graphql"], &[])).json(&query);
                return self.answer(asked).await.map(|answer| extras(&answer));
            }
            let of = format!("repo:{owner}/{name} is:pr is:open");
            let query = [
                ("q", &*of),
                ("sort", "created"),
                ("order", "desc"),
                ("per_page", "30"),
            ];
            let found: Found = self.get(&["search", "issues"], &query).await?;
            let found = found.items.into_iter();
            Ok(found.map(|at| (at.number, (at.comments, false))).collect())
        };
        match tokio::time::timeout(EXTRAS_WITHIN, asked).await {
            Ok(Ok(extras)) => extras,
            Ok(Err(_)) | Err(_) => Extras::new(),
        }
    }
}

/// The name of the account `token` is a sign-in of, and the address GitHub
/// gives it to commit with: it takes no mail and shows nobody the person's
/// own, and what is committed with it is the account's on GitHub.
pub(super) async fn committer(api: &str, token: String) -> Option<(String, String)> {
    let asking = Asking::new(api, Some(token)).ok()?;
    let Account { id, login } = asking.get(&["user"], &[]).await.ok()?;
    let email = format!("{id}+{login}@users.noreply.github.com");
    Some((login, email))
}

/// The repositories `token` can open with `query` in their names, those
/// pushed to last first. GitHub's own search looks only through everybody's
/// at once, so a name is looked for in what it lists.
pub(super) async fn repositories(
    api: &str,
    token: String,
    query: &str,
) -> Result<Vec<GitHubRepository>, Trouble> {
    let asking = Asking::new(api, Some(token))?;
    let query = query.trim().to_lowercase();
    let pages = if query.is_empty() { 1 } else { PAGES };
    let pages = (1..=pages).map(|page| {
        let (asking, page) = (&asking, page.to_string());
        async move {
            let asked = [("sort", "pushed"), ("per_page", "100"), ("page", &*page)];
            asking
                .get::<Vec<Openable>>(&["user", "repos"], &asked)
                .await
        }
    });
    let pages = futures_util::future::try_join_all(pages).await?;
    let named = pages.into_iter().flatten();
    let named = named.filter(|one| one.full_name.to_lowercase().contains(&query));
    let found = named.map(|one| GitHubRepository {
        address: git_facts::remote_identity(&format!("github.com/{}", one.full_name)),
        pushed_at_ms: one.pushed_at.map(jiff::Timestamp::as_millisecond),
        is_private: one.private,
    });
    Ok(found.take(PAGE).collect())
}

/// Reads `repository` from the GitHub API at `api`, signed in with `token`
/// where there is one. It ends within [`WITHIN`], or soon after.
pub(super) async fn read(api: &str, repository: &str, token: Option<String>) -> OnGitHub {
    let failed = |trouble| OnGitHub {
        trouble: Some(trouble),
        ..OnGitHub::default()
    };
    let Some((owner, name)) = on_github(repository) else {
        return failed(Trouble::Elsewhere);
    };
    let asking = match Asking::new(api, token) {
        Ok(asking) => asking,
        Err(trouble) => return failed(trouble),
    };
    let of = |what| ["repos", owner, name, what];
    let (named, activity, pulls) = (of("branches"), of("activity"), of("pulls"));
    let whole = [("per_page", "100")];
    let newest = [
        ("state", "open"),
        ("sort", "created"),
        ("direction", "desc"),
        ("per_page", "30"),
    ];
    let (itself, named, activity, pulls, extras) = tokio::join!(
        asking.get::<Repository>(&named[..3], &[]),
        asking.get::<Vec<NamedBranch>>(&named, &whole),
        asking.get::<Vec<Activity>>(&activity, &whole),
        asking.get::<Vec<Pull>>(&pulls, &newest),
        asking.extras(owner, name),
    );
    let (pulls, trouble) = match pulls {
        Ok(pulls) => (pulls, None),
        Err(trouble) => (Vec::new(), Some(trouble)),
    };
    OnGitHub {
        default_branch: itself.map_or_else(|_| String::new(), |it| it.default_branch),
        // Without the names nothing says a branch is gone but a deletion.
        branches: match (named, activity) {
            (Ok(named), activity) => branches(named, activity.unwrap_or_default()),
            (Err(_), Ok(activity)) => Branches {
                all: false,
                ..branches(Vec::new(), activity)
            },
            (Err(_), Err(_)) => Branches::default(),
        },
        pull_requests: pull_requests(pulls, &extras),
        trouble,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_is_there_unless_it_was_deleted_last() {
        let act = |of: &str, what: &str, second| Activity {
            of: format!("refs/heads/{of}"),
            activity_type: what.into(),
            after: format!("{of} at {second}"),
            timestamp: jiff::Timestamp::from_second(second).unwrap(),
        };
        let named = |name: &str| NamedBranch {
            name: name.into(),
            commit: Commit { sha: "old".into() },
        };
        let queue = "gh-readonly-queue/main/pr-1";
        let activity = vec![
            act("gone", "branch_deletion", 9),
            act("again", "branch_creation", 8),
            act(queue, "branch_creation", 7),
            act("again", "branch_deletion", 6),
            act("gone", "push", 5),
            act("main", "push", 4),
        ];
        let found = branches(vec![named("gone"), named("main"), named("quiet")], activity);
        let there = |name: &str| found.there.get(name).cloned();
        assert_eq!(there("again"), Some(("again at 8".into(), Some(8))));
        assert_eq!(there("main"), Some(("main at 4".into(), Some(4))));
        assert_eq!(there("quiet"), Some(("old".into(), None)));
        assert_eq!((there("gone"), there(queue)), (None, None));
        assert!(found.lacks("gone") && found.lacks("never heard of"));
        assert!(!found.lacks("quiet") && !found.lacks("again"));
        // With a full page there may be others.
        let page = (0..PAGE).map(|n| named(&n.to_string())).collect();
        assert!(!branches(page, Vec::new()).lacks("another"));
    }

    #[test]
    fn what_was_asked_too_often_is_told_from_what_is_refused() {
        for (status, none_left, expected) in [
            (401, false, Trouble::SignedOut),
            (403, true, Trouble::TooOften),
            (403, false, Trouble::Refused),
            (404, false, Trouble::NotSeen),
            (429, false, Trouble::TooOften),
            (502, false, Trouble::Unreached),
        ] {
            let status = StatusCode::from_u16(status).unwrap();
            assert_eq!(trouble(status, none_left), expected, "{status}");
        }
    }

    #[test]
    fn only_an_owner_and_a_name_on_github_is_asked_of_it() {
        assert_eq!(on_github("github.com/acme/shop"), Some(("acme", "shop")));
        for elsewhere in [
            "gitlab.com/acme/shop",
            "github.com/acme",
            "github.com/acme/shop/more",
            "/srv/shop",
        ] {
            assert_eq!(on_github(elsewhere), None, "{elsewhere}");
        }
    }
}
