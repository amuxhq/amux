//! Where new work in a repository can start: the branches a checkout here
//! knows, said at once, and then what GitHub has.

mod github;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::{StreamExt as _, stream};
use git_facts::remote_identity;
pub(crate) use github::API;
use github::{OnGitHub, Trouble};
use prost::Message as _;
use sign_ins::GITHUB;
use wire::list_start_points_request::Of;
use wire::shared_sign_in::SignIn;
use wire::{
    ErrorCode, GitHubTrouble, ListGitHubRepositoriesResponse, ListStartPointsResponse,
    SharedSignIn, StartBranch,
};

use crate::grpc::{EventStream, wire_error};
use crate::runtime::ProfileRuntime;
use crate::shared::sign_ins::SIGN_IN;

/// The most branches answered: a repository of many people has thousands,
/// and one that is not listed can be named all the same.
const MOST: usize = 300;

/// A checkout on this host.
#[derive(Clone, Debug, Default)]
struct Here {
    default_branch: String,
    branches: BTreeMap<String, git_facts::Branch>,
}

impl Here {
    fn read(root: &Path) -> Self {
        let branches = git_facts::branches(root).unwrap_or_else(|error| {
            tracing::warn!(root = %root.display(), %error, "reading the branches failed");
            BTreeMap::new()
        });
        Self {
            default_branch: git_facts::configured::default_branch(root).unwrap_or_default(),
            branches,
        }
    }
}

/// The sign-in GitHub is asked with.
#[derive(Clone, Debug, Default)]
struct AskedAs {
    /// The device whose own it is; none for the one sandboxes have.
    device: Option<String>,
    signed_in: bool,
}

/// What the call answers with, of what is known by then.
fn answer(
    here: Option<&Here>,
    there: Option<&OnGitHub>,
    asked_as: &AskedAs,
) -> ListStartPointsResponse {
    let default_branch = [
        there.map(|there| &there.default_branch),
        here.map(|here| &here.default_branch),
    ];
    let mut default_branch = default_branch.into_iter().flatten();
    let default_branch = default_branch.find(|name| !name.is_empty());
    let default_branch = default_branch.cloned().unwrap_or_default();

    let mut found: BTreeMap<&str, (i64, StartBranch)> = BTreeMap::new();
    for (name, branch) in here.iter().flat_map(|here| &here.branches) {
        let on_github = there.and_then(|there| there.branches.there.get(name));
        let gone = there.is_some_and(|there| there.branches.lacks(name));
        let only_here = gone || (branch.origin.is_none() && on_github.is_none());
        if only_here && branch.here.is_none() {
            continue;
        }
        // Pushed since origin was last fetched, from here or elsewhere.
        let pushed = on_github.is_some_and(|(commit, _)| branch.here.as_ref() == Some(commit));
        let said = StartBranch {
            name: name.clone(),
            checked_out: branch.checked_out,
            unpushed_commits: if pushed { 0 } else { branch.unpushed },
            only_here,
        };
        found.insert(name, (branch.worked_at, said));
    }
    for (name, (_, pushed_at)) in there.iter().flat_map(|there| &there.branches.there) {
        let (worked_at, _) = found.entry(name).or_insert_with(|| {
            let name = name.clone();
            let said = StartBranch {
                name,
                ..StartBranch::default()
            };
            (0, said)
        });
        *worked_at = pushed_at.unwrap_or_default().max(*worked_at);
    }
    found.remove(&*default_branch);
    let mut branches: Vec<(i64, StartBranch)> = found.into_values().collect();
    // Those of one time stay in the order of their names.
    branches.sort_by_key(|(worked_at, _)| std::cmp::Reverse(*worked_at));
    branches.truncate(MOST);

    let trouble = there.and_then(|there| there.trouble);
    ListStartPointsResponse {
        branches: branches.into_iter().map(|(_, branch)| branch).collect(),
        pull_requests: there.map_or_else(Vec::new, |there| there.pull_requests.clone()),
        no_pull_requests: trouble.map(|trouble| why(trouble, here.is_some(), asked_as)),
        default_branch,
    }
}

/// Why pull requests are not listed, and without a checkout branches, in a
/// person's words.
fn why(trouble: Trouble, checkout: bool, asked_as: &AskedAs) -> String {
    let (missing, type_one) = match checkout {
        true => ("pull requests", "Type a pull request’s number."),
        false => (
            "branches and pull requests",
            "Type a branch, or a pull request’s number.",
        ),
    };
    let signed_in = asked_as.signed_in;
    let (the_sign_in, to_sign_in) = match &asked_as.device {
        // Without gh there, Devices has no GitHub to sign in to.
        Some(device) => (
            format!("The GitHub sign-in on {device}"),
            format!("sign in with GitHub’s gh on {device}"),
        ),
        None => (
            "The GitHub sign-in for sandboxes".to_owned(),
            "sign in to GitHub for sandboxes".to_owned(),
        ),
    };
    match trouble {
        Trouble::Elsewhere if checkout => {
            "amux lists pull requests only of repositories on GitHub.".to_owned()
        }
        Trouble::Elsewhere => {
            "This device has no copy of this repository to read its branches from. Type one."
                .to_owned()
        }
        Trouble::Unreached => {
            format!("GitHub didn’t answer, so {missing} aren’t listed. {type_one}")
        }
        Trouble::SignedOut => {
            format!("{the_sign_in} no longer works. Sign in again to list {missing}.")
        }
        Trouble::NotSeen if signed_in => {
            format!("{the_sign_in} can’t see this repository. {type_one}")
        }
        Trouble::NotSeen => {
            format!("If this repository is private, {to_sign_in} to list {missing}.")
        }
        Trouble::TooOften if signed_in => {
            format!("GitHub won’t answer for a while, so {missing} aren’t listed. {type_one}")
        }
        Trouble::TooOften => format!(
            "GitHub answers little without a sign-in. To list {missing}, {to_sign_in}, or try \
             again in an hour."
        ),
        Trouble::Refused => format!("GitHub wouldn’t list {missing}. {type_one}"),
    }
}

impl ProfileRuntime {
    /// Says where new work in `of` can start: what a checkout here knows as
    /// soon as it is read, and then what GitHub has too.
    pub(crate) async fn list_start_points(
        self: &Arc<Self>,
        of: Of,
    ) -> Result<EventStream<ListStartPointsResponse>, wire::Error> {
        // A worktree is made on this host, with what this host is signed in with.
        let device = matches!(of, Of::Folder(_)).then(|| {
            let edge = self.edge();
            edge.map_or_else(|| "this device".to_owned(), |edge| edge.host_name())
        });
        let (root, repository) = match of {
            Of::Folder(folder) => {
                self.asked_about(Path::new(&folder));
                os::task::aside(move || worked_in(&folder))
                    .await
                    .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))??
            }
            Of::Repository(repository) => {
                let repository = remote_identity(&repository);
                (self.checkout_of(&repository), Some(repository))
            }
        };
        // Asked while the checkout is read. Dropping the call leaves it to
        // end by itself, within seconds.
        let me = self.clone();
        let there = tokio::spawn(async move {
            let api = me.launch().github_api;
            let repository = repository.unwrap_or_default();
            let token = match &device {
                Some(_) => me.github_token_here().await,
                None => me.github_token(),
            };
            let there = github::read(&api, &repository, token.clone()).await;
            let asked_as = AskedAs {
                signed_in: token.is_some(),
                device,
            };
            if let (Some(token), None) = (token, &asked_as.device) {
                me.heard_of_token(&token, there.trouble);
            }
            (there, asked_as)
        });
        let here = match root {
            Some(root) => os::task::aside(move || Here::read(&root)).await.ok(),
            None => None,
        };
        let first = here
            .as_ref()
            .map(|here| answer(Some(here), None, &AskedAs::default()));
        let whole = async move {
            let (there, asked_as) = there.await.unwrap_or_else(|_| {
                let there = OnGitHub {
                    trouble: Some(Trouble::Unreached),
                    ..OnGitHub::default()
                };
                (there, AskedAs::default())
            });
            answer(here.as_ref(), Some(&there), &asked_as)
        };
        let said = stream::iter(first).chain(stream::once(whole));
        Ok(said.map(Ok).boxed())
    }

    /// The person's repositories on GitHub with `query` in their names, those
    /// worked on last first.
    pub(crate) async fn github_repositories(&self, query: &str) -> ListGitHubRepositoriesResponse {
        let api = self.launch().github_api;
        let found = match self.github_token() {
            Some(token) => {
                let found = github::repositories(&api, token.clone(), query).await;
                self.heard_of_token(&token, found.as_ref().err().copied());
                found
            }
            None => Err(Trouble::SignedOut),
        };
        let (repositories, trouble) = match found {
            Ok(repositories) => (repositories, GitHubTrouble::Unspecified),
            Err(trouble) => (
                Vec::new(),
                match trouble {
                    Trouble::SignedOut | Trouble::NotSeen => GitHubTrouble::SignIn,
                    Trouble::TooOften => GitHubTrouble::TooOften,
                    Trouble::Elsewhere | Trouble::Unreached | Trouble::Refused => {
                        GitHubTrouble::NoAnswer
                    }
                },
            ),
        };
        ListGitHubRepositoriesResponse {
            repositories,
            trouble: trouble as i32,
        }
    }

    /// The name and address commits are made with by the account sandboxes
    /// are signed in to GitHub with, where there is one and GitHub says.
    pub(crate) async fn github_committer(&self) -> Option<(String, String)> {
        let token = self.github_token()?;
        github::committer(&self.launch().github_api, token).await
    }

    /// Has the shared sign-in end where GitHub refused its `token`, which
    /// nothing else tells of, and last again where GitHub takes it after all.
    fn heard_of_token(&self, token: &str, trouble: Option<Trouble>) {
        let works = match trouble {
            Some(Trouble::SignedOut) => false,
            None => true,
            Some(_) => return,
        };
        let now = self.clock_now();
        let name = format!("{SIGN_IN}{GITHUB}");
        let heard = self.shared().revise(&name, |held: &mut SharedSignIn, _| {
            let same = matches!(&held.sign_in, Some(SignIn::Token(held)) if held == token);
            if same && works {
                held.ends_at_ms = None;
            } else if same && held.ends_at_ms.is_none() {
                held.ends_at_ms = Some(now);
            }
        });
        if let Err(error) = heard {
            tracing::warn!(%error, "whether GitHub takes the shared sign-in was not kept");
        }
    }

    /// The sign-in sandboxes have with GitHub.
    fn github_token(&self) -> Option<String> {
        let name = format!("{SIGN_IN}{GITHUB}");
        self.shared().read(|list| {
            let sign_in = SharedSignIn::decode(list.get(&name)?).ok()?;
            match sign_in.sign_in? {
                SignIn::Token(token) => Some(token),
                _ => None,
            }
        })
    }
}

/// The working tree `folder` is in, and the repository it is a checkout of
/// where it has an origin.
fn worked_in(folder: &str) -> Result<(Option<PathBuf>, Option<String>), wire::Error> {
    let folder = Path::new(folder);
    if git_facts::working_tree(folder).is_none() {
        return Err(wire_error(
            ErrorCode::FailedPrecondition,
            format!("{} is not in a git repository", folder.display()),
        ));
    }
    Ok((Some(folder.to_owned()), git_facts::origin(folder)))
}

#[cfg(test)]
mod tests;
