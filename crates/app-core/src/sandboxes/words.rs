//! What is said about sandboxes. A client words what it shows itself, but
//! these say what somebody else's service did and what to do about it, and
//! must read alike on a phone, a computer and in a terminal: they are
//! written once, here, and every client draws them as given.

use wire::{SandboxSize, SandboxTrouble, SetUpStep, StandIn};

use super::ProviderKind;

/// A provider's site, where the person is sent to do something there.
pub(super) struct Pages {
    pub(super) billing: &'static str,
    pub(super) status: &'static str,
}

impl ProviderKind {
    pub(crate) fn of(kind: wire::SandboxProviderKind) -> Option<Self> {
        match kind {
            wire::SandboxProviderKind::Boat => Some(Self::Boat),
            wire::SandboxProviderKind::Sprites => Some(Self::Sprites),
            wire::SandboxProviderKind::E2b => Some(Self::E2b),
            wire::SandboxProviderKind::Server => Some(Self::Server),
            wire::SandboxProviderKind::Unspecified => None,
        }
    }

    pub fn wire(self) -> wire::SandboxProviderKind {
        match self {
            Self::Boat => wire::SandboxProviderKind::Boat,
            Self::Sprites => wire::SandboxProviderKind::Sprites,
            Self::E2b => wire::SandboxProviderKind::E2b,
            Self::Server => wire::SandboxProviderKind::Server,
        }
    }

    /// The company, as it writes its own name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Boat => "boat",
            Self::Sprites => "Fly Sprites",
            Self::E2b => "E2B",
            Self::Server => "Your Server",
        }
    }

    /// What it costs, where one is chosen.
    pub(super) fn about(self) -> &'static str {
        match self {
            Self::Boat => "$20 a month covers about 1,100 hours",
            Self::Sprites => "Pay for what you use",
            Self::E2b => "$100 of credit to start",
            Self::Server => "A Linux server you own",
        }
    }

    pub(super) fn pages(self) -> Option<Pages> {
        Some(match self {
            Self::Boat => Pages {
                billing: "https://boat.dev/dashboard?tab=billing",
                status: "https://status.boat.dev",
            },
            Self::Sprites => Pages {
                billing: "https://fly.io/dashboard/personal/billing",
                status: "https://status.flyio.net",
            },
            Self::E2b => Pages {
                billing: "https://console.e2b.dev/?tab=billing",
                status: "https://status.e2b.dev",
            },
            Self::Server => return None,
        })
    }

    /// What to do on the page that has just opened.
    pub(super) fn make_a_key(self) -> &'static str {
        match self {
            Self::Boat => {
                "Copy a key from boat’s API Keys page, which has just opened, and come back. \
                 A key of the kind “ci” is enough."
            }
            Self::Sprites => {
                "Choose Create Token on Fly’s Sprites page, which has just opened, copy the \
                 token, and come back."
            }
            Self::E2b => {
                "Copy a key from E2B’s API Keys page, which has just opened, and come back."
            }
            Self::Server => "",
        }
    }

    /// What is true of this provider alone and worth knowing before
    /// connecting it.
    pub(super) fn beware(self) -> Option<&'static str> {
        match self {
            Self::E2b => Some(
                "An E2B sandbox stays on for up to an hour after its agent finishes when none \
                 of your devices is on.",
            ),
            Self::Boat | Self::Sprites | Self::Server => None,
        }
    }

    /// Whether `text`, copied somewhere, is one of its keys: what else is on
    /// a clipboard is nobody's business.
    pub(super) fn is_key(self, text: &str) -> bool {
        let text = text.trim();
        let plain = (text.chars())
            .all(|letter| letter.is_ascii_alphanumeric() || "_-+/=.,:|".contains(letter));
        plain
            && match self {
                Self::Boat => text.starts_with("boat_") && text.len() >= 24,
                Self::E2b => text.starts_with("e2b_") && text.len() >= 24,
                // Fly's say nothing of what they are, but are long.
                Self::Sprites => text.len() >= 60,
                Self::Server => false,
            }
    }
}

pub(super) const KEY_IS_SHARED: &str = "Your devices share the key. Sandboxes never get it.";
pub(super) const READS_EVERYTHING: &str =
    "An agent can read everything in its sandbox, your sign-ins and .env files included.";
pub(super) const CARRY_ON: &str = "Agents that are working carry on. New ones can’t start.";
pub(crate) const WHERE: &str = "Where should sandboxes run?";
pub(super) const NONE_IDLE: &str = "All of them are working.";

/// What git is signed in to, among the programs sandboxes are.
pub(crate) const GITHUB: &str = "github";

/// What sandboxes can be signed in to, in the order they are listed: the
/// agents amux runs by itself, and GitHub.
pub(super) fn programs() -> impl Iterator<Item = &'static str> {
    let agents = wire::agents::own().map(|agent| agent.id);
    agents.chain([GITHUB])
}

/// What a program is called.
pub(crate) fn program(id: &str) -> &str {
    match id {
        GITHUB => "GitHub",
        id => wire::agents::name_or_id(id),
    }
}

/// `github.com/acme/shop` as a person says it.
pub(crate) fn repository(address: &str) -> &str {
    address.rsplit('/').next().unwrap_or(address)
}

/// What a provider says of a key is a word or two: `unauthorized`.
pub(super) fn key_refused(said: &str) -> String {
    format!("That key didn’t work: {said}")
}

pub(super) fn key_ended(provider: &str) -> String {
    format!("amux can’t use your {provider} account any more.")
}

pub(super) fn plan_refuses(provider: &str) -> String {
    format!("{provider} won’t start another sandbox.")
}

pub(super) fn waits_for_another(server: bool) -> &'static str {
    match server {
        true => {
            "Your sandboxes are using all the memory they may. This starts when another sleeps."
        }
        false => "Starts when another sandbox sleeps.",
    }
}

pub(super) fn slow(provider: &str) -> String {
    format!("{provider} is slow to start sandboxes right now. amux keeps trying.")
}

pub(super) fn server_offline(server: &str) -> String {
    format!("{server} is offline. This starts when it’s back.")
}

pub(super) const NEVER_ANSWERED: &str =
    "This sandbox started but didn’t answer, so amux stopped it.";

pub(super) fn gone(provider: &str) -> String {
    format!("{provider} no longer has this sandbox.")
}

pub(super) fn needs_pro(provider: &str) -> String {
    format!("Sandboxes on {provider} need amux Pro. They’re still in your {provider} account.")
}

pub(super) fn not_set_up(repository: &str) -> String {
    format!("{repository} isn’t fully set up.")
}

pub(super) fn waits_for_setup(repository: &str) -> String {
    format!("Starts when {repository} is ready.")
}

/// How far what a chat waits for is.
pub(super) fn set_up_step(step: SetUpStep) -> Option<&'static str> {
    Some(match step {
        SetUpStep::Looking => "What it says of its own setup is being tried on a fresh machine.",
        SetUpStep::WorkingOut => "An agent is working out how to set it up, in a chat of its own.",
        SetUpStep::Asking => "The agent setting it up has a question for you.",
        SetUpStep::Trying => "Its setup is being tried on a fresh machine.",
        SetUpStep::Keeping => "Its setup works. That machine is being saved for new sandboxes.",
        SetUpStep::Unspecified => return None,
    })
}

/// The same in the chat of the agent that works it out, while that has
/// nothing to do.
pub(super) fn own_set_up_step(step: SetUpStep) -> Option<&'static str> {
    Some(match step {
        SetUpStep::Trying => "This setup is being tried on a fresh machine.",
        SetUpStep::Keeping => "This setup works. That machine is being saved for new sandboxes.",
        _ => return None,
    })
}

/// A phone does nothing while it is put away, and a computer nothing while
/// it is asleep.
pub(super) fn needs_device(device: &str) -> String {
    format!("Open amux on {device} to carry on. The setup began there.")
}

pub(super) const UPDATING: &str = "Its packages have changed since it was set up.";

pub(super) fn updating(repository: &str) -> String {
    format!("Updating {repository}.")
}

pub(super) fn setting_up(repository: &str) -> String {
    format!("Setting up {repository}.")
}

/// Where new sandboxes start ready: what in them is only pretended.
pub(super) fn starts_ready(stand_ins: &[StandIn]) -> String {
    let each: Vec<&str> = stand_ins.iter().map(|one| &*one.what).collect();
    match each.is_empty() {
        true => "Sandboxes start ready".to_owned(),
        false => format!("Sandboxes start ready, with {}", each.join(" and ")),
    }
}

/// The line of a repository that is being set up.
pub(super) fn being_set_up(step: SetUpStep, waits_for: Option<&str>) -> String {
    match (waits_for, step) {
        (Some(device), _) => format!("Being set up. Open amux on {device} to carry on"),
        (None, SetUpStep::Asking) => "Being set up. The agent has a question for you".to_owned(),
        (None, SetUpStep::Trying | SetUpStep::Looking) => {
            "Being set up. Its setup is being tried".to_owned()
        }
        (None, _) => "Being set up".to_owned(),
    }
}

pub(super) fn out_of_memory(size: Option<&SandboxSize>) -> String {
    match size.filter(|size| size.memory_gb > 0) {
        Some(size) => format!("This sandbox ran out of memory at {} GB.", size.memory_gb),
        None => "This sandbox ran out of memory.".to_owned(),
    }
}

/// What a bigger machine means here: the same one, or the next.
pub(super) fn bigger(to: &SandboxSize, repository: &str, resizes: bool) -> String {
    let gb = to.memory_gb;
    match resizes {
        true => format!("It restarts with {gb} GB. Its files stay."),
        false => format!("New sandboxes for {repository} get {gb} GB. This one can’t change."),
    }
}

pub(super) const NEARLY_FULL: &str = "This sandbox is nearly out of room.";

pub(crate) fn signed_out(program_id: &str) -> String {
    format!("Sandboxes are signed out of {}.", program(program_id))
}

pub(crate) fn not_signed_in(program_id: &str) -> String {
    format!("Sandboxes aren’t signed in to {} yet.", program(program_id))
}

pub(crate) const PRIVATE_NEEDS_GITHUB: &str =
    "A private repository can’t be cloned, and nothing can be pushed, without it.";

pub(super) fn from_another_setup(count: usize) -> String {
    match count {
        1 => "1 sandbox from another setup of amux.".to_owned(),
        count => format!("{count} sandboxes from another setup of amux."),
    }
}

/// Before the first sandbox of a repository that does not say how it is set
/// up, and of one that does.
pub(crate) fn first_sandbox(repository: &str, agent: &str, has_script: bool) -> String {
    match has_script {
        true => format!(
            "{repository} already says how to set itself up, in `.agents/setup`. amux tries \
             that first. Your agent starts when it’s done."
        ),
        false => format!(
            "Nothing in {repository} says how to set it up, so amux works that out first, in a \
             chat of its own. It takes about ten minutes of your {agent} plan, once. Your \
             agent starts when it’s done."
        ),
    }
}

pub(super) const LOOKS_LIKE_PRODUCTION: &str = "Looks like production. Best left out";

/// Asked of a pull request before its code runs. It is `known` when the
/// repository was seen to have it.
pub(crate) fn from_outside(number: u32, known: bool, sandbox: bool) -> String {
    let who = match known {
        true => format!("#{number} was written by someone who can’t push to this repository."),
        false => format!("amux can’t tell who wrote #{number}."),
    };
    let beside = match sandbox {
        true => "your sign-ins",
        false => "your own files and sign-ins",
    };
    format!("{who} Its code runs beside {beside}.")
}

/// A size as it is picked: "8 GB, 4 CPUs".
pub(super) fn size(size: &SandboxSize) -> String {
    let cpus = match size.cpus {
        1 => "1 CPU".to_owned(),
        cpus => format!("{cpus} CPUs"),
    };
    match size.cpus {
        0 => format!("{} GB", size.memory_gb),
        _ => format!("{} GB, {cpus}", size.memory_gb),
    }
}

/// How many of a repository's sandboxes there are of each.
pub(super) fn counted_awake(awake: usize, asleep: usize) -> Option<String> {
    let parts = [(awake, "awake"), (asleep, "asleep")].into_iter();
    let parts = parts.filter(|(count, _)| *count > 0);
    let parts: Vec<String> = parts.map(|(count, of)| format!("{count} {of}")).collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn counted(count: u32, one: &str, many: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    }
}

/// What deleting a sandbox would lose, a line for each thing nobody else
/// has.
pub(crate) fn unpushed(work: &[wire::UnpushedWork]) -> Vec<String> {
    let several = work.len() > 1;
    let lines = work.iter().flat_map(|at| {
        let folder = at.folder.rsplit('/').next().unwrap_or(&at.folder);
        let placed = move |line: String| match several && !folder.is_empty() {
            true => format!("{line} in {folder}"),
            false => line,
        };
        let commits = at.branches.iter().map(|branch| {
            let commits = counted(branch.commits, "commit", "commits");
            format!("{commits} on {}", branch.name)
        });
        let changed = (at.changed_files > 0)
            .then(|| counted(at.changed_files, "changed file", "changed files"));
        let stashes = (at.stashes > 0).then(|| counted(at.stashes, "stash", "stashes"));
        commits.chain(changed).chain(stashes).map(placed)
    });
    lines.collect()
}

pub(crate) const NOTHING_UNPUSHED: &str = "Everything in it is pushed.";
pub(crate) const LOSES: &str = "This isn’t pushed, and goes with the sandbox:";
pub(crate) const CANNOT_LOOK: &str =
    "amux couldn’t look inside, so there may be work in it that isn’t pushed.";

/// Whether the trouble is of the provider or the account, so that it says
/// the same of every sandbox there.
pub(super) fn of_provider(trouble: SandboxTrouble) -> bool {
    matches!(
        trouble,
        SandboxTrouble::SignIn
            | SandboxTrouble::Plan
            | SandboxTrouble::Busy
            | SandboxTrouble::ServerOffline
            | SandboxTrouble::NeedsPro
    )
}

/// Something a lost device held, by its name on the shared list: what to
/// call it, where to make another, and what then to do in amux.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Held {
    pub(crate) name: String,
    pub(crate) detail: &'static str,
    pub(crate) url: Option<&'static str>,
}

pub(crate) fn held_program(id: &str) -> Held {
    let (detail, url) = match wire::agents::own_provider(id) {
        Some(agent) => (agent.sign_out_hint, Some(agent.sign_out_url)),
        None if id == GITHUB => (
            "Revoke it on GitHub’s page, then sign in again here.",
            Some("https://github.com/settings/applications"),
        ),
        None => ("Sign out there, then sign in again here.", None),
    };
    Held {
        name: format!("{} sign-in", program(id)),
        detail,
        url,
    }
}

pub(crate) fn held_key(kind: ProviderKind) -> Held {
    let url = match kind {
        ProviderKind::Boat => Some("https://boat.dev/dashboard?tab=api-keys"),
        ProviderKind::Sprites => Some("https://fly.io/dashboard/personal/sprites/tokens"),
        ProviderKind::E2b => Some("https://console.e2b.dev/?tab=keys"),
        ProviderKind::Server => None,
    };
    Held {
        name: format!("{} key", kind.name()),
        detail: "Delete the old key there, make another, and connect again here.",
        url,
    }
}

pub(crate) fn held_env(repository_address: &str, path: &str) -> Held {
    Held {
        name: format!("{path} of {}", repository(repository_address)),
        detail: "Replace the secrets in it where each came from.",
        url: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clipboard_is_taken_for_a_key_only_when_it_is_one() {
        let long = |start: &str| format!("{start}{}", "a1".repeat(32));
        assert!(ProviderKind::Boat.is_key(&long("boat_")));
        assert!(ProviderKind::Boat.is_key(&format!("  {}\n", long("boat_"))));
        assert!(ProviderKind::E2b.is_key(&long("e2b_")));
        assert!(ProviderKind::Sprites.is_key(&long("")));
        for (kind, text) in [
            (ProviderKind::Boat, "boat_".to_owned()),
            (ProviderKind::Boat, long("e2b_")),
            (ProviderKind::E2b, "fix the totals in the cart".to_owned()),
            (ProviderKind::Sprites, "hunter2".to_owned()),
            (ProviderKind::Sprites, "words ".repeat(20)),
            (ProviderKind::Server, long("boat_")),
        ] {
            assert!(!kind.is_key(&text), "{kind:?} took {text:?}");
        }
    }

    #[test]
    fn what_is_not_pushed_is_said_a_line_each() {
        let shop = wire::UnpushedWork {
            folder: "/work/shop".into(),
            changed_files: 3,
            stashes: 1,
            branches: vec![wire::UnpushedBranch {
                name: "fix-totals".into(),
                commits: 2,
            }],
        };
        let lines = ["2 commits on fix-totals", "3 changed files", "1 stash"];
        assert_eq!(unpushed(std::slice::from_ref(&shop)), lines);
        let docs = wire::UnpushedWork {
            folder: "/work/docs".into(),
            changed_files: 1,
            ..Default::default()
        };
        assert_eq!(
            unpushed(&[shop, docs])[2..],
            ["1 stash in shop", "1 changed file in docs"]
        );
        assert!(unpushed(&[]).is_empty());
    }
}
