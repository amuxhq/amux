//! What is said about sandboxes. A client words what it shows itself, but
//! these say what somebody else's service did and what to do about it, and
//! must read alike on a phone, a computer and in a terminal: they are
//! written once, here, and every client draws them as given.

use sandbox_core::device::Trouble;
use ui_state::StoppedBy;
use wire::agents::{SandboxSignIn, SignsIn};
use wire::{SandboxSize, SandboxStep, SandboxTrouble};

use super::ProviderKind;
use super::text::SharedText;

impl ProviderKind {
    pub(crate) fn of(kind: wire::SandboxProviderKind) -> Option<Self> {
        match kind {
            wire::SandboxProviderKind::Boat => Some(Self::Boat),
            wire::SandboxProviderKind::Sprites => Some(Self::Sprites),
            wire::SandboxProviderKind::E2b => Some(Self::E2b),
            wire::SandboxProviderKind::Device => Some(Self::Device),
            wire::SandboxProviderKind::Unspecified => None,
        }
    }

    pub fn wire(self) -> wire::SandboxProviderKind {
        match self {
            Self::Boat => wire::SandboxProviderKind::Boat,
            Self::Sprites => wire::SandboxProviderKind::Sprites,
            Self::E2b => wire::SandboxProviderKind::E2b,
            Self::Device => wire::SandboxProviderKind::Device,
        }
    }

    /// The company, as it writes its own name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Boat => "boat",
            Self::Sprites => "Fly Sprites",
            Self::E2b => "E2B",
            Self::Device => "Your Device",
        }
    }

    /// Who the person pays for the machines.
    pub(super) fn company(self) -> &'static str {
        match self {
            Self::Sprites => "Fly",
            Self::Boat | Self::E2b => self.name(),
            Self::Device => "",
        }
    }

    /// What it costs, where one is chosen.
    pub(super) fn about(self) -> &'static str {
        match self {
            Self::Boat => "$20 a month covers about 550 hours",
            Self::Sprites => "Pay for what you use",
            Self::E2b => "$100 of credit to start",
            Self::Device => "Yours, nothing more to pay",
        }
    }

    /// Where it says whether it works.
    pub(super) fn status_page(self) -> Option<&'static str> {
        match self {
            Self::Boat => Some("https://status.boat.dev"),
            Self::Sprites => Some("https://status.flyio.net"),
            Self::E2b => Some("https://status.e2b.dev"),
            Self::Device => None,
        }
    }

    /// What to do on the page that has just opened.
    pub(super) fn make_a_key(self) -> &'static str {
        match self {
            Self::Boat => {
                "Copy a key from boat’s API Keys page, which has just opened, and come back. \
                 A key of the kind “ci” is enough. Choose the longest lifetime it offers."
            }
            Self::Sprites => {
                "Choose Create Token on Fly’s Sprites page, which has just opened, copy the \
                 token, and come back."
            }
            Self::E2b => {
                "Copy a key from E2B’s API Keys page, which has just opened, and come back."
            }
            Self::Device => "",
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
            Self::Boat | Self::Sprites | Self::Device => None,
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
                Self::Device => false,
            }
    }
}

pub(super) const KEY_IS_SHARED: &str = "Your devices share the key. Sandboxes never get it.";
pub(super) const READS_EVERYTHING: &str =
    "An agent can read everything in its sandbox, your sign-ins and shared files included.";
pub(super) const CARRY_ON: &str = "Agents that are working carry on. New ones can’t start.";
pub(crate) const WHERE: &str = "Where should sandboxes run?";
pub(super) const NONE_IDLE: &str = "All of them are working.";

/// What git is signed in to, among the programs sandboxes are.
pub(crate) const GITHUB: &str = "github";

/// What sandboxes can be signed in to, in the order they are listed: the
/// agents amux knows, but for one each sandbox signs in by itself, and GitHub.
pub(super) fn programs() -> impl Iterator<Item = &'static str> {
    let agents = wire::agents::PROVIDERS.iter();
    let agents = agents.filter(|agent| agent.in_sandboxes != SandboxSignIn::Each);
    agents.map(|agent| agent.id).chain([GITHUB])
}

/// Whether amux can sign `program` in, rather than a person at a terminal.
pub(crate) fn signs_in(program: &str) -> bool {
    program == GITHUB
        || wire::agents::provider(program).is_some_and(|it| it.signs_in != SignsIn::Terminal)
}

/// Whether an agent starts in a sandbox that has no sign-in for it: it works
/// without one, or its person signs it in from its chat.
pub(crate) fn works_signed_out(program: &str) -> bool {
    let known = wire::agents::provider(program).map(|known| known.in_sandboxes);
    matches!(known, Some(SandboxSignIn::Keys | SandboxSignIn::Each))
}

/// Gives sandboxes the API key found on this device.
pub(crate) const USE_KEY: &str = "Use the API Key Here";

/// What there is to do on a page the program opened by itself.
pub(super) fn on_page(program: &str) -> Option<&'static str> {
    (program == wire::agents::claude().id)
        .then_some("Choose your subscription and press Authorize.")
}

/// What a sign-in for sandboxes gives them.
pub(super) fn sandboxes_get(program: &str) -> &'static str {
    match program {
        it if it == wire::agents::claude().id => {
            "Sandboxes get this sign-in and nothing else on your Claude account. It lasts a year."
        }
        _ => "Every sandbox gets this sign-in. The one on your devices stays as it is.",
    }
}

/// A Mac nobody is signed in at keeps its keychain shut.
pub(super) fn unlock(mac: &str, program: &str) -> String {
    format!("{program} can’t save its sign-in while {mac} is locked. Unlock it, then try again.")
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

pub(super) const WAITS_FOR_ANOTHER: &str = "Starts when another sandbox sleeps.";

/// `computer` begins the sentence.
pub(super) fn short_of_memory(computer: &str) -> String {
    format!("{computer} is short of memory. This starts when another sandbox sleeps.")
}

pub(super) fn paused(computer: &str) -> String {
    format!("Paused until {computer} has memory.")
}

pub(super) const GOES_ON: &str = "It goes on by itself, where it was.";

/// `computer` begins the sentence.
pub(super) fn disk_nearly_full(computer: &str) -> String {
    format!("{computer}’s disk is nearly full.")
}

pub(super) fn sleep_until_free(wanted_gb: u32, used_gb: u32) -> String {
    format!("Sandboxes sleep until {wanted_gb} GB is free. They use {used_gb} GB.")
}

/// They have what their person gave them of the disk.
pub(super) fn disk_used_up(disk_gb: u32) -> String {
    format!("Sandboxes use all {disk_gb} GB of disk they may.")
}

pub(super) const MORE_DISK: &str = "This starts when one is deleted, or they may use more.";

/// Puts the chat called `name` to sleep.
pub(super) fn sleep(name: &str) -> String {
    format!("Sleep “{name}”")
}

pub(super) fn starts_used(provider: &str) -> String {
    format!("You’ve used all the starts your {provider} plan includes for now.")
}

/// Of a device that nobody has said is the person's.
pub(super) const IF_IT_IS_YOURS: &str = "If it is, it can start your sandboxes and offer your \
     secrets by name, and it holds your sandboxes’ sign-ins and shared files. It can’t open a \
     secret by itself.";

/// `at` is a time of day.
pub(crate) fn starts_from(at: &str) -> String {
    format!("This can start from {at}.")
}

/// A provider's own sentence, so that it is not taken for amux's.
pub(super) fn provider_says(provider: &str, said: &str) -> String {
    format!("{provider} says: “{}”", said.trim())
}

/// What the chat says it is at while its sandbox starts, beside a clock.
pub(super) fn starting(step: SandboxStep, repository: &str) -> String {
    match step {
        SandboxStep::Cloning => format!("Getting {repository}"),
        SandboxStep::SettingUp => format!("Setting up {repository}"),
        SandboxStep::Updating => format!("Updating {repository}"),
        _ => "Starting the sandbox".to_owned(),
    }
}

pub(super) fn takes_long(provider: &str) -> String {
    format!("{provider} is taking longer than usual. amux keeps trying.")
}

pub(super) fn slow(provider: &str) -> String {
    format!("{provider} is slow to start sandboxes right now. amux keeps trying.")
}

pub(super) fn computer_offline(computer: &str) -> String {
    format!("{computer} is offline. This starts when it’s back.")
}

/// `downloaded` is a percentage, while there is something to download.
pub(super) fn computer_unready(computer: &str, downloaded: Option<u32>) -> String {
    match downloaded {
        Some(done) => format!("Starts when {computer} is ready. {done}% downloaded."),
        None => format!("Starts when {computer} is ready."),
    }
}

/// A chat's reason as a list has room for it, and who can do something about
/// it; none for what does not stop its agent. `from` is whether it is known
/// from when it can start: that time comes after the words.
pub(super) fn stopped(
    trouble: SandboxTrouble,
    provider: &str,
    from: bool,
) -> Option<(StoppedBy, String)> {
    let by = match () {
        () if trouble == SandboxTrouble::Gone => StoppedBy::Gone,
        () if known(trouble).is_some_and(Trouble::only_the_person_can_fix_it) => {
            StoppedBy::ThePerson
        }
        () => StoppedBy::Waiting,
    };
    let words = match trouble {
        SandboxTrouble::StartsUsed if from => "Can start from".to_owned(),
        SandboxTrouble::StartsUsed | SandboxTrouble::Busy => format!("Waiting for {provider}"),
        SandboxTrouble::TooManyAwake => "Waiting for another sandbox".to_owned(),
        SandboxTrouble::Paused => paused(provider).trim_end_matches('.').to_owned(),
        SandboxTrouble::DeviceOffline => format!("Starts when {provider} is back"),
        SandboxTrouble::DeviceGettingReady => format!("Starts when {provider} is ready"),
        SandboxTrouble::SignIn => format!("Reconnect {provider}"),
        SandboxTrouble::Plan | SandboxTrouble::Refused => format!("{provider} won’t start this"),
        SandboxTrouble::NeedsPro => format!("{provider} needs amux Pro"),
        SandboxTrouble::NeverAnswered => "Its sandbox didn’t start".to_owned(),
        SandboxTrouble::Gone => gone(provider).trim_end_matches('.').to_owned(),
        SandboxTrouble::Unspecified
        | SandboxTrouble::SetUpFailed
        | SandboxTrouble::OutOfMemory
        | SandboxTrouble::EndedForMemory
        | SandboxTrouble::DiskNearlyFull => return None,
    };
    Some((by, words))
}

pub(super) fn refused(provider: &str) -> String {
    format!("{provider} won’t start this sandbox.")
}

/// A price names a plan as a provider's own page does; without one it is
/// whichever they have.
pub(super) fn plan_lacks(
    provider: &str,
    plan: &wire::SandboxPlan,
    size: &wire::SandboxSize,
) -> String {
    let gb = size.memory_gb;
    match plan.dollars {
        Some(dollars) => format!("{provider}’s ${dollars} plan doesn’t have {gb} GB machines."),
        None => format!("Your {provider} plan doesn’t have {gb} GB machines."),
    }
}

/// The size to have instead of one that was refused.
pub(super) fn smaller(size: &wire::SandboxSize) -> String {
    format!("Use {} GB Instead", size.memory_gb)
}

pub(super) const ENDED_FOR_MEMORY: &str = "This sandbox ran out of memory and started again.";
pub(super) const LOST_WHAT_RAN: &str = "Its files are here. What was running isn’t.";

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

pub(super) const STARTS_READY: &str = "Sandboxes start ready";

/// A person said yes, and nobody has run it yet.
pub(super) const GETTING_READY: &str = "Getting new sandboxes ready";

/// There is a script and no copy of what it did.
pub(super) const SETS_ITSELF_UP: &str = "Each new sandbox sets it up";

pub(super) const NONE_KEPT: &str =
    "Each new sandbox sets it up. One couldn’t be kept ready; amux tries again in a day.";

/// Before why.
pub(super) const NOT_SET_UP: &str = "Couldn’t be set up.";

/// Before the chat that changed it.
pub(super) fn set_up_changed(day: &str) -> String {
    format!("Setup changed {day} in")
}

/// On a proposed setup, with the author's name in bold: whoever wrote what
/// the agent worked on may have had it write what is asked about.
pub(super) fn from_a_strangers_pull_request(author: &str) -> String {
    match author {
        "" => "This chat works on a pull request, and amux can’t tell who wrote it. Read the \
               change before you accept it."
            .to_owned(),
        author => format!(
            "This chat works on a pull request by **{author}**, who isn’t on your team. Read the \
             change before you accept it."
        ),
    }
}

/// What the agent that proposed a setup is told, as its person's words, where
/// they want it in the repository too.
pub(crate) fn open_a_pull_request(repository: &str) -> String {
    format!(
        "Please also open a pull request that adds the setup you proposed to {repository}, apart \
         from your other work. Git leaves `.agents/setup` and `.agents/resume` out here, so add \
         them with `git add --force`."
    )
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

pub(crate) fn first_sandbox(repository: &str) -> String {
    format!("First sandbox for {repository}.")
}

/// What comes before the task there. It `says` itself how it is set up, or its
/// agent finds out.
pub(crate) fn sets_up_first(repository: &str, says: bool) -> String {
    let first = match says {
        true => "amux runs its `.agents/setup` before your agent starts.".to_owned(),
        false => format!("Your agent sets {repository} up before it starts on your task."),
    };
    format!("{first} It takes a few minutes, once: later sandboxes start ready.")
}

pub(crate) const GIT_HAS_NOT: &str = "Files Git doesn’t have";
pub(super) const GIT_HAS: &str = "A branch has this file in Git. Its sandbox uses that one.";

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
            match branch.name.as_str() {
                "" => format!("{commits} on no branch"),
                name => format!("{commits} on {name}"),
            }
        });
        let changed = (at.changed_files > 0)
            .then(|| counted(at.changed_files, "changed file", "changed files"));
        let stashes = (at.stashes > 0).then(|| counted(at.stashes, "stash", "stashes"));
        let unknown = (!at.unknown.is_empty()).then(|| "Anything Git couldn’t read".to_owned());
        let lines = commits.chain(changed).chain(stashes).chain(unknown);
        lines.map(placed)
    });
    lines.collect()
}

/// The same in a line, for a list of several sandboxes.
pub(super) fn unpushed_in_short(work: &[wire::UnpushedWork]) -> Option<String> {
    let sum = |of: fn(&wire::UnpushedWork) -> u32| work.iter().map(of).sum::<u32>();
    let commits = sum(|at| at.branches.iter().map(|branch| branch.commits).sum());
    let parts = [
        (commits, "commit", "commits"),
        (sum(|at| at.changed_files), "changed file", "changed files"),
        (sum(|at| at.stashes), "stash", "stashes"),
    ];
    let parts = parts.into_iter().filter(|(count, ..)| *count > 0);
    let mut parts: Vec<_> = parts
        .map(|(count, one, many)| counted(count, one, many))
        .collect();
    if work.iter().any(|at| !at.unknown.is_empty()) {
        parts.push("something Git couldn’t read".to_owned());
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// How long a sandbox has slept, said after "asleep" or a computer's name:
/// "since yesterday", "3 weeks". None for one that was up today.
pub(super) fn slept(since_ms: i64, now: &jiff::Zoned) -> Option<String> {
    let since = jiff::Timestamp::from_millisecond(since_ms).ok()?;
    let since = since.to_zoned(now.time_zone().clone()).date();
    match (now.date() - since).get_days() {
        ..1 => None,
        1 => Some("since yesterday".to_owned()),
        days @ 2..14 => Some(format!("{days} days")),
        days => Some(format!("{} weeks", days / 7)),
    }
}

/// What becomes of a person's `count` sandboxes with `company` once amux has
/// no key to it.
pub(super) fn disconnected_stay(count: usize, company: &str) -> String {
    match count {
        0 => "None of your sandboxes are there.".to_owned(),
        1 => format!(
            "1 sandbox stays in your {company} account. You may go on paying {company} for it, \
             and amux can’t reach it until you connect again."
        ),
        count => format!(
            "{count} sandboxes stay in your {company} account. You may go on paying {company} for \
             them, and amux can’t reach them until you connect again."
        ),
    }
}

/// What goes with `count` sandboxes on this computer as amux does. Work in
/// those called `lost` isn't pushed, and `unseen` couldn't be asked.
pub(super) fn go_with_amux(
    on_mac: bool,
    count: usize,
    lost: &[&str],
    unseen: &[&str],
) -> Vec<String> {
    let here = match on_mac {
        true => "This Mac",
        false => "This computer",
    };
    let mut lines = vec![match count {
        0 => return Vec::new(),
        1 => format!("{here} has 1 sandbox. It and its chats go too."),
        count => format!("{here} has {count} sandboxes. They and their chats go too."),
    }];
    if !lost.is_empty() {
        let which = match count {
            1 => "it".to_owned(),
            _ => format!("{} of them", lost.len()),
        };
        lines.push(format!(
            "Work in {which} isn’t pushed: {}.",
            lost.join(", ")
        ));
    }
    if !unseen.is_empty() {
        lines.push(format!(
            "amux couldn’t look inside {}, so there may be work that isn’t pushed.",
            unseen.join(", ")
        ));
    }
    lines
}

pub(crate) const NOTHING_UNPUSHED: &str = "Everything in it is pushed.";
pub(crate) const LOSES: &str = "This isn’t pushed, and goes with the sandbox:";
pub(crate) const CANNOT_LOOK: &str =
    "amux couldn’t look inside, so there may be work in it that isn’t pushed.";

/// `trouble` as what decides about sandboxes knows it; none where the sandbox
/// itself says it, and is up.
pub(crate) fn known(trouble: SandboxTrouble) -> Option<Trouble> {
    match trouble {
        SandboxTrouble::Gone => Some(Trouble::Gone),
        SandboxTrouble::SignIn => Some(Trouble::SignIn),
        SandboxTrouble::Plan => Some(Trouble::Plan),
        SandboxTrouble::NeedsPro => Some(Trouble::NeedsPro),
        SandboxTrouble::Refused => Some(Trouble::Refused),
        SandboxTrouble::NeverAnswered => Some(Trouble::NeverAnswered),
        SandboxTrouble::TooManyAwake => Some(Trouble::TooManyAwake),
        SandboxTrouble::Paused => Some(Trouble::Paused),
        SandboxTrouble::StartsUsed => Some(Trouble::StartsUsed),
        SandboxTrouble::Busy => Some(Trouble::Busy),
        SandboxTrouble::DeviceOffline => Some(Trouble::DeviceOffline),
        SandboxTrouble::DeviceGettingReady => Some(Trouble::DeviceGettingReady),
        SandboxTrouble::Unspecified
        | SandboxTrouble::SetUpFailed
        | SandboxTrouble::OutOfMemory
        | SandboxTrouble::EndedForMemory
        | SandboxTrouble::DiskNearlyFull => None,
    }
}

pub(super) fn is_hopeless(trouble: SandboxTrouble) -> bool {
    known(trouble).is_some_and(Trouble::is_hopeless)
}

/// Whether the trouble is of the provider or the account, so that it says
/// the same of every sandbox there.
pub(super) fn of_provider(trouble: SandboxTrouble) -> bool {
    known(trouble).is_some_and(Trouble::is_the_accounts)
}

/// Something a lost device held, by its name on the shared list: what to
/// call it, where to make another, and what then to do in amux.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Held {
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) url: Option<&'static str>,
}

pub(crate) fn held_program(id: &str) -> Held {
    let (detail, url) = match wire::agents::provider(id) {
        Some(agent) if agent.sign_out_url.is_empty() => (
            "Revoke the key where you made it, then give sandboxes another.",
            None,
        ),
        Some(agent) => (agent.sign_out_hint, Some(agent.sign_out_url)),
        None if id == GITHUB => (
            "Revoke it on GitHub’s page, then sign in again here.",
            Some("https://github.com/settings/applications"),
        ),
        None => ("Sign out there, then sign in again here.", None),
    };
    Held {
        name: format!("{} sign-in", program(id)),
        detail: detail.to_owned(),
        url,
    }
}

pub(crate) fn held_key(kind: ProviderKind) -> Held {
    let url = match kind {
        ProviderKind::Boat => Some("https://boat.dev/dashboard?tab=api-keys"),
        ProviderKind::Sprites => Some("https://fly.io/dashboard/personal/sprites/tokens"),
        ProviderKind::E2b => Some("https://console.e2b.dev/?tab=keys"),
        ProviderKind::Device => None,
    };
    Held {
        name: format!("{} key", kind.name()),
        detail: "Delete the old key there, make another, and connect again here.".to_owned(),
        url,
    }
}

pub(crate) fn held_file(repository_address: &str, path: &str) -> Held {
    Held {
        name: format!("{path} of {}", repository(repository_address)),
        detail: "Replace the secrets in it where each came from.".to_owned(),
        url: None,
    }
}

pub(super) const PERSONAL: &str = "Your instructions and skills";
pub(super) const EVERY_NEW_ONE: &str =
    "Every new sandbox gets these. The files on your computers stay as they are.";
pub(super) const NOT_COPIED: &str =
    "MCP servers, plugins and hooks aren’t copied: they hold sign-ins and paths of one computer.";
pub(super) const KEYS_SHOW: &str = "Values of keys show when you select them.";
pub(super) const NOT_TEXT: &str = "It isn’t text, so it can’t be changed here.";
pub(super) const COPIED_ONCE: &str = "They’re copied once. From then on you edit them in amux, and what you import again takes the \
     place of what is there.";
pub(super) const NOTHING_PERSONAL: &str = "There are no instructions or skills for agents here.";

pub(super) fn of_its_sandboxes(address: &str) -> String {
    let name = repository(address);
    format!("For sandboxes of {name}. The file on your computer isn’t touched.")
}

/// What a person's instructions and skills come to, in short.
pub(crate) fn told_and_skills(is_told: bool, skills: usize) -> String {
    let skills = match skills {
        0 => None,
        1 => Some("1 skill".to_owned()),
        count => Some(format!("{count} skills")),
    };
    match (is_told, skills) {
        (true, Some(skills)) => format!("AGENTS.md and {skills}"),
        (true, None) => "AGENTS.md".to_owned(),
        (false, Some(skills)) => skills,
        (false, None) => "None yet".to_owned(),
    }
}

/// What a skill is for, and how many scripts it has.
pub(super) fn skill(about: &str, scripts: u32) -> String {
    let scripts = match scripts {
        0 => None,
        1 => Some("1 script".to_owned()),
        count => Some(format!("{count} scripts")),
    };
    let about = Some(about.to_owned()).filter(|about| !about.is_empty());
    let parts: Vec<String> = [about, scripts].into_iter().flatten().collect();
    parts.join(" · ")
}

/// When a shared file was changed, and by whom but the person.
pub(super) fn changed(at_ms: i64, by_an_agent: bool, now: &jiff::Zoned) -> String {
    const HOUR: i64 = 60;
    let minutes = (now.timestamp().as_millisecond() - at_ms) / 60_000;
    let ago = |count: i64, one: &str| match count {
        1 => format!("1 {one} ago"),
        count => format!("{count} {one}s ago"),
    };
    let when = match minutes {
        ..1 => "just now".to_owned(),
        1..HOUR => ago(minutes, "minute"),
        minutes if minutes < 24 * HOUR => ago(minutes / HOUR, "hour"),
        _ => crate::devices::list::day_words(at_ms, now).unwrap_or_default(),
    };
    match by_an_agent {
        true => format!("Changed {when}, by an agent"),
        false => format!("Changed {when}"),
    }
}

/// What comes of taking `of` away.
pub(super) fn removes(of: &SharedText) -> String {
    match of {
        SharedText::File { repository: at, .. } => format!(
            "Sandboxes of {} no longer get it, and those that have it lose it. The file on your \
             computer isn’t touched.",
            repository(at)
        ),
        SharedText::Instructions => {
            "Sandboxes no longer get them, and those that have them lose them. The files on your \
             computers stay as they are."
                .to_owned()
        }
        SharedText::Skill(_) => {
            "Sandboxes no longer get it, and those that have it lose it. The files on your \
             computers stay as they are."
                .to_owned()
        }
    }
}

pub(super) fn proposes(repository: &str, changes: bool) -> String {
    match changes {
        true => format!("Change how sandboxes for {repository} start?"),
        false => format!("Set up sandboxes for {repository} like this?"),
    }
}

/// What comes of a yes to a proposed setup. `new_on` is the computer in hand,
/// for a repository's first: it is not said of each change after it.
pub(super) fn comes_of_it(repository: &str, new_on: Option<wire::ThisComputer>) -> String {
    let done = format!("Every later sandbox of {repository} starts with it done");
    match new_on {
        Some(this) => format!("{done}. It’s one script for {} and the cloud", this.within),
        None => done,
    }
}

/// What a proposed setup adds to a file: the names, which are all a person is
/// shown of it.
pub(super) fn adds(names: &[String]) -> String {
    let mut named: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    let last = named.pop().unwrap_or_default();
    let named = match named.is_empty() {
        true => last,
        false => format!("{} and {last}", named.join(", ")),
    };
    format!("Adds {named}, as it is in this sandbox")
}

/// Files of a repository were shared, just now.
pub(super) fn shared(count: usize, repository: &str) -> String {
    match count {
        1 => format!("Shared a file with every sandbox of {repository}"),
        count => format!("Shared {count} files with every sandbox of {repository}"),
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
            (ProviderKind::Device, long("boat_")),
        ] {
            assert!(!kind.is_key(&text), "{kind:?} took {text:?}");
        }
    }

    #[test]
    fn a_file_says_when_it_was_changed_and_by_whom() {
        let now: jiff::Zoned = "2030-05-04T12:00[UTC]".parse().unwrap();
        let ago = |minutes: i64| now.timestamp().as_millisecond() - minutes * 60_000;
        for (minutes, by_an_agent, expected) in [
            (0, false, "Changed just now"),
            (1, false, "Changed 1 minute ago"),
            (125, true, "Changed 2 hours ago, by an agent"),
            (24 * 60, false, "Changed yesterday"),
            (3 * 24 * 60, true, "Changed 1 May, by an agent"),
        ] {
            assert_eq!(changed(ago(minutes), by_an_agent, &now), expected);
        }
    }

    #[test]
    fn uninstalling_says_which_sandboxes_go_with_work_nobody_else_has() {
        let two = ["Upgrade to Next 17", "Tax rules for Norway"];
        assert_eq!(
            go_with_amux(true, 7, &two, &[]),
            [
                "This Mac has 7 sandboxes. They and their chats go too.",
                "Work in 2 of them isn’t pushed: Upgrade to Next 17, Tax rules for Norway.",
            ]
        );
        assert_eq!(
            go_with_amux(false, 1, &[], &["Resize the photos"]),
            [
                "This computer has 1 sandbox. It and its chats go too.",
                "amux couldn’t look inside Resize the photos, so there may be work that isn’t \
                 pushed.",
            ]
        );
        assert!(go_with_amux(true, 0, &[], &[]).is_empty());
    }

    #[test]
    fn how_long_one_slept_is_said_in_days_then_weeks() {
        let now: jiff::Zoned = "2026-12-29T09:00[Europe/Berlin]".parse().unwrap();
        let slept = |at: &str| {
            let at: jiff::Zoned = format!("{at}[Europe/Berlin]").parse().unwrap();
            slept(at.timestamp().as_millisecond(), &now)
        };
        assert_eq!(slept("2026-12-29T00:10"), None);
        assert_eq!(slept("2026-12-30T00:10"), None, "a clock that is ahead");
        assert_eq!(
            slept("2026-12-28T23:50").as_deref(),
            Some("since yesterday")
        );
        assert_eq!(slept("2026-12-16T12:00").as_deref(), Some("13 days"));
        assert_eq!(slept("2026-12-15T12:00").as_deref(), Some("2 weeks"));
        assert_eq!(slept("2026-10-26T12:00").as_deref(), Some("9 weeks"));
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
            ..Default::default()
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
        let torn = wire::UnpushedWork {
            branches: vec![wire::UnpushedBranch {
                name: String::new(),
                commits: 1,
            }],
            unknown: "git status: index file corrupt".into(),
            ..Default::default()
        };
        assert_eq!(
            unpushed(&[torn]),
            ["1 commit on no branch", "Anything Git couldn’t read"]
        );
        assert!(unpushed(&[]).is_empty());
    }
}
