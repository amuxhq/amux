//! What is said about sandboxes. A client words what it shows itself, but
//! these say what somebody else's service did and what to do about it, and
//! must read alike on a phone, a computer and in a terminal: they are
//! written once, here, and every client draws them as given.

use sandbox_core::device::Trouble;
use ui_state::StoppedBy;
use wire::agents::{SandboxSignIn, SignsIn};
use wire::clouds::Cloud;
use wire::{Platform, SandboxSize, SandboxStep, SandboxTrouble};

use super::ProviderKind;
use super::text::SharedText;
use crate::Why;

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

    /// The company it is; none for a person's own computer.
    pub(crate) fn cloud(self) -> Option<&'static Cloud> {
        wire::clouds::cloud(self.wire())
    }

    /// What its machines go by. A person's own computer goes by its name.
    pub fn name(self) -> &'static str {
        self.cloud().map_or("Your Computer", |cloud| cloud.name)
    }

    /// What it is like, where one is chosen.
    pub(super) fn traits(self) -> &'static str {
        match self {
            Self::Sprites => "Pay for what you use. Quick to wake. In Virginia",
            Self::E2b => "$100 of credit to start. Quick to wake",
            Self::Boat => "From $20 a month. Cheapest for a lot of work, slower to wake",
            Self::Device => "",
        }
    }

    /// What its page calls the key made there.
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Sprites => "token",
            Self::Boat | Self::E2b | Self::Device => "key",
        }
    }

    /// Who the person pays for the machines.
    pub(super) fn company(self) -> &'static str {
        self.cloud().map_or("", |cloud| cloud.company)
    }

    /// What to do on the page that has just opened, with what to press there
    /// between pairs of asterisks. `takes_copied` is whether amux sees that it
    /// was copied.
    pub(super) fn make_a_key(self, takes_copied: bool) -> String {
        let make = match self {
            Self::Sprites => "Press **Create Token**, then **Copy**.",
            Self::E2b => "Copy a key from its API Keys page.",
            Self::Boat => {
                "Copy a key from its API Keys page. One of the kind “ci” is enough. Choose the \
                 longest lifetime it offers."
            }
            Self::Device => "",
        };
        let then = match takes_copied {
            true => "amux picks it up from there.",
            false => "Then paste it here.",
        };
        format!("Your browser is open. {make} {then}")
    }

    /// What surprises people about this provider, said once: before they
    /// connect it.
    pub(super) fn beware(self) -> Option<&'static str> {
        match self {
            Self::Sprites => Some(
                "Sandboxes run in Virginia. Fly’s Free plan holds three, counting the one amux \
                 prepares. Its Developer plan has no monthly fee and holds more.",
            ),
            Self::E2b => Some(
                "The free plan allows up to 8 GB. It pauses a sandbox after an hour, and amux \
                 resumes it when one of your devices is on.",
            ),
            Self::Boat => Some(
                "Programs left running stop about ten minutes after a sandbox sleeps. Whatever is \
                 in your boat default environment reaches these sandboxes. 16 GB needs boat’s \
                 $100 plan.",
            ),
            Self::Device => None,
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
pub(crate) const WHERE: &str = "Where should sandboxes run?";
pub(crate) const THEY_KEEP_RUNNING: &str =
    "They keep running when your devices are off. The provider bills you for the machines.";

pub(super) fn cloud_needs_pro(company: &str) -> String {
    format!(
        "Sandboxes in the cloud need amux Pro. {company} charges you for the machines, separately."
    )
}

pub(super) const PRO_ADDS: &str = "The relay, which lets your devices and cloud sandboxes talk to each other wherever they \
     are. It’s encrypted end to end, so amux can’t read any of it.";

/// `days` of it are free, for an account that has never had it.
pub(super) fn try_pro(days: u32) -> String {
    match days {
        0 => "Get Pro".to_owned(),
        1 => "Try Pro Free for 1 Day".to_owned(),
        days => format!("Try Pro Free for {days} Days"),
    }
}

pub(super) const WHAT_ONE_IS: &str =
    "A sandbox is a machine of its own for one piece of work, on your computer or in the cloud.";

/// On a computer of the person's, called `computer` within a sentence.
pub(super) fn free(computer: &str, platform: Platform) -> String {
    // One that people close and carry is on, and still asleep.
    let state = match platform {
        Platform::Macos => "awake",
        _ => "on",
    };
    format!("Free. Works while {computer} is {state}")
}

pub(super) const NOT_ON_WINDOWS: &str = "Windows can’t run sandboxes yet";

/// What setting a computer up gets, and what a sandbox there can't reach.
/// `this` is whether it is the one the person is at.
pub(super) fn set_up_on(computer: &str, this: bool, platform: Platform) -> String {
    match (platform, this) {
        (Platform::Macos, true) => format!(
            "Each sandbox is a Linux machine of its own on {computer}. It can’t reach your files, \
             your other programs or your home network."
        ),
        (Platform::Macos, false) => format!(
            "Each sandbox is a Linux machine of its own on {computer}. It can’t reach {computer}’s \
             files, its other programs or the network {computer} is on."
        ),
        (_, true) => format!(
            "Each sandbox is a machine of its own on {computer}. It can’t reach your files or the \
             network {computer} is on."
        ),
        (_, false) => format!(
            "Each sandbox is a machine of its own on {computer}. It can’t reach {computer}’s files \
             or the network {computer} is on."
        ),
    }
}

pub(super) const DOWNLOADS: &str = "Downloads about 1 GB, once.";

/// What turning them off on a computer takes with it. `unpushed` is how many
/// of them have work that is nowhere else, as far as each has said.
pub(super) fn turning_off_deletes(count: usize, used_gb: u32, unpushed: usize) -> String {
    let (what, whose) = match count {
        0 => return "It has none now.".to_owned(),
        1 => ("sandbox and its chats".to_owned(), "it"),
        count => (format!("{count} sandboxes and their chats"), "them"),
    };
    let frees = match used_gb {
        0 => String::new(),
        gb => format!(", and frees {gb} GB"),
    };
    let work = match (unpushed, count) {
        (0, _) => format!("Unpushed work in {whose} is deleted too."),
        (_, 1) => "Work in it isn’t pushed:".to_owned(),
        (unpushed, _) => format!("Work in {unpushed} of them isn’t pushed:"),
    };
    format!("This deletes its {what}{frees}. {work}")
}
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
pub(crate) const KEY_FOUND: &str = "Found on this device. Sandboxes can work with it";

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
    format!("Reconnect {provider}. Its key ended.")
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
    format!("Paused: {computer} is low on memory.")
}

pub(super) const CONTINUES: &str = "It continues from where it stopped once there’s enough.";

/// `computer` begins the sentence.
pub(super) fn disk_nearly_full(computer: &str) -> String {
    format!("{computer}’s disk is nearly full.")
}

pub(super) fn sleep_until_free(wanted_gb: u32, used_gb: u32) -> String {
    format!("Sandboxes stay asleep until {wanted_gb} GB is free. They’re using {used_gb} GB.")
}

/// They have what their person gave them of the disk.
pub(super) fn disk_used_up(disk_gb: u32) -> String {
    format!("Sandboxes have used all {disk_gb} GB you allow.")
}

pub(super) const MORE_DISK: &str = "To start this one, delete a sandbox or allow more.";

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
    format!("{computer} is offline.")
}

pub(super) fn computer_unready(computer: &str) -> String {
    format!("Starts when {computer} is ready.")
}

/// `downloaded` is a percentage, while there is something to download, and
/// `closes` that the app has a window to be closed.
pub(super) fn meanwhile(downloaded: Option<u32>, closes: bool) -> Option<String> {
    let done = downloaded.map(|done| match done {
        100 => "Unpacking, adding the agents.".to_owned(),
        done => format!("{done}% downloaded."),
    });
    let closes = closes.then(|| "You can close this window.".to_owned());
    let said: Vec<_> = done.into_iter().chain(closes).collect();
    (!said.is_empty()).then(|| said.join(" "))
}

/// A chat's reason as a list has room for it, and who can do something about
/// it; none for what does not stop its agent. `from` is whether it is known
/// from when it can start: that time comes after the words. The provider is
/// called as in a sentence it `starts`, and within one.
pub(super) fn stopped(
    trouble: SandboxTrouble,
    starts: &str,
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
        SandboxTrouble::Plan | SandboxTrouble::Refused => format!("{starts} won’t start this"),
        SandboxTrouble::NeedsPro => format!("{starts} needs amux Pro"),
        SandboxTrouble::NeverAnswered => "Its sandbox didn’t start".to_owned(),
        SandboxTrouble::Gone => gone(starts).trim_end_matches('.').to_owned(),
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
    if let Some(count) = plan.holds {
        return format!(
            "{provider}’s Free plan holds {count} sandboxes, counting the one amux prepares."
        );
    }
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

/// Said once Pro ends: whoever never had it hears of it as they connect.
pub(super) fn needs_pro(provider: &str) -> String {
    format!("amux Pro has ended. Sandboxes on {provider} need it.")
}

pub(super) fn still_there(company: &str) -> String {
    format!("They’re still in your {company} account.")
}

pub(super) fn lost(provider: &str) -> String {
    format!("{} Anything that wasn’t pushed is lost.", gone(provider))
}

pub(super) fn not_set_up(repository: &str) -> String {
    format!("{repository}’s setup failed. The agent is working without it.")
}

/// What the agent is asked, in its person's words. It was told what failed as
/// it happened.
pub(super) fn fix_the_setup(repository: &str) -> String {
    format!("The setup of {repository} failed in this sandbox. Find out why and fix it.")
}

pub(super) const CLEAR_SPACE: &str =
    "This sandbox is nearly out of room. Delete what you don’t need here.";

/// `on` is each provider that keeps a copy with the setup done.
pub(super) fn starts_ready(on: &[String]) -> String {
    match on {
        [rest @ .., last] if !rest.is_empty() => {
            format!("Starts ready on {} and {last}", rest.join(", "))
        }
        on => format!("Starts ready on {}", on.concat()),
    }
}

/// A person said yes, and nobody has run it yet.
pub(super) const GETTING_READY: &str = "Getting new sandboxes ready";

/// There is a script and no copy of what it did.
pub(super) const SETS_ITSELF_UP: &str = "Each new sandbox sets it up";

pub(super) const NONE_KEPT: &str = "Each new sandbox runs the setup itself. amux couldn’t keep one \
                                    ready, and will try again in a day.";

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

pub(super) const NO_FEE_AND_MORE: &str = "Its Developer plan has no monthly fee and holds more.";

pub(super) fn nearly_full(disk: Option<&wire::DiskUse>) -> String {
    match disk {
        Some(wire::DiskUse { used_gb, total_gb }) => {
            format!("This sandbox is nearly out of room ({used_gb} of {total_gb} GB).")
        }
        None => "This sandbox is nearly out of room.".to_owned(),
    }
}

pub(crate) fn signed_out(program_id: &str) -> String {
    format!("Sandboxes are signed out of {}.", program(program_id))
}

pub(crate) fn not_signed_in(program_id: &str) -> String {
    format!("Sandboxes aren’t signed in to {} yet.", program(program_id))
}

/// Over machines in the person's account at `provider` that are no sandbox any
/// of their devices has.
pub(super) fn nobody_knows(count: usize, provider: &str) -> String {
    let sandboxes = match count {
        1 => "1 sandbox".to_owned(),
        count => format!("{count} sandboxes"),
    };
    format!("{sandboxes} on {provider} that none of your devices recognise")
}

/// What becomes of `count` sandboxes in an account that is disconnected.
pub(super) fn you_still_pay(count: usize, company: &str) -> String {
    let (stay, them) = match count {
        0 => return format!("None of your sandboxes are in your {company} account."),
        1 => ("1 sandbox stays".to_owned(), "it"),
        count => (format!("{count} sandboxes stay"), "them"),
    };
    format!(
        "{stay} in your {company} account. You may still be paying {company} for {them}, and amux \
         can’t reach {them} until you connect again."
    )
}

pub(super) const FORGETS: &str = "The agent in the next sandbox will work out the setup again and \
                                  ask you. Your existing sandboxes don’t change.";
pub(super) const THESE_GO: &str =
    "Deleted 28 days after you settle them, once everything is pushed.";

/// The question before all of a provider's go.
pub(super) fn delete_all(count: usize, provider: &str) -> String {
    match count {
        1 => format!("Delete the Sandbox on {provider}?"),
        count => format!("Delete {count} Sandboxes on {provider}?"),
    }
}

pub(super) fn deletes(count: usize) -> String {
    match count {
        1 => "This deletes the sandbox and its chats.".to_owned(),
        count => format!("This deletes {count} sandboxes and their chats."),
    }
}

/// How many days after `at_ms` today is, by the calendar.
fn days_since(at_ms: i64, now: &jiff::Zoned) -> i64 {
    let at = jiff::Timestamp::from_millisecond(at_ms).unwrap_or_default();
    let at = at.to_zoned(now.time_zone().clone()).date();
    let days = at.until(now.date()).map_or(0, |span| span.get_days());
    i64::from(days).max(0)
}

/// "1 day", "5 days", "3 weeks".
fn so_many_days(days: i64) -> String {
    match days {
        1 => "1 day".to_owned(),
        days if days < 14 => format!("{days} days"),
        days => format!("{} weeks", days / 7),
    }
}

/// How long something has been so: "today", "5 days", "9 weeks".
pub(super) fn for_so_long(at_ms: i64, now: &jiff::Zoned) -> String {
    match days_since(at_ms, now) {
        0 => "today".to_owned(),
        days => so_many_days(days),
    }
}

/// The same after what is so: "5 min", "since yesterday", "3 weeks".
pub(super) fn since_or_so_long(at_ms: i64, now: &jiff::Zoned) -> String {
    match days_since(at_ms, now) {
        0 => match (now.timestamp().as_millisecond() - at_ms) / 60_000 {
            minutes @ ..60 => format!("{} min", minutes.max(1)),
            minutes @ 60..120 => format!("{} hour", minutes / 60),
            minutes => format!("{} hours", minutes / 60),
        },
        1 => "since yesterday".to_owned(),
        days => so_many_days(days),
    }
}

pub(super) fn so_old(at_ms: i64, now: &jiff::Zoned) -> String {
    match days_since(at_ms, now) {
        0 => "made today".to_owned(),
        days => format!("{} old", so_many_days(days)),
    }
}

/// When a start is to be had: today's by its time alone.
pub(super) fn from_when(at_ms: i64, now: &jiff::Zoned) -> String {
    let Ok(at) = jiff::Timestamp::from_millisecond(at_ms) else {
        return String::new();
    };
    let at = at.to_zoned(now.time_zone().clone());
    let day = match at.date() == now.date() {
        true => "",
        false => " on %A",
    };
    at.strftime(&format!("%H:%M{day}")).to_string()
}

/// The days until something is, at the latest.
fn days_to(at_ms: i64, now_ms: i64) -> i64 {
    const DAY: i64 = 24 * 60 * 60 * 1000;
    (at_ms - now_ms + DAY - 1).div_euclid(DAY)
}

fn in_days(days: i64) -> String {
    match days {
        ..1 => "today".to_owned(),
        1 => "in 1 day".to_owned(),
        days => format!("in {days} days"),
    }
}

/// When a settled sandbox goes by itself.
pub(super) fn goes_in(at_ms: i64, now: &jiff::Zoned) -> String {
    let now = now.timestamp().as_millisecond();
    format!("goes {}", in_days(days_to(at_ms, now)))
}

/// Whose a sign-in that works is, and what becomes of it. One that ends in a
/// year needs nobody's thought yet.
pub(super) fn signed_in(
    at: &wire::ProgramSignInStatus,
    renewed_by: Option<&str>,
    now_ms: i64,
) -> String {
    let who = match at.account.as_deref().unwrap_or_default() {
        "" => SIGNED_IN.to_owned(),
        account if at.program == GITHUB => format!("{SIGNED_IN} as {account}"),
        account => format!("{SIGNED_IN} · {account}"),
    };
    let ends = at.ends_at_ms.map(|ends| days_to(ends, now_ms));
    match (renewed_by, ends) {
        (Some(device), _) => format!("{who}, renewed by {device}"),
        (None, Some(days @ ..=31)) => format!("{who}, ends {}", in_days(days)),
        (None, _) => who,
    }
}

/// Why a settled sandbox doesn't go by itself; none where it does.
pub(super) fn stays(work: &[wire::UnpushedCount]) -> Option<String> {
    let work = unpushed_in_short(work)?;
    let is_one = work.starts_with("1 ") && !work.contains(", ") || work.starts_with("something");
    let is = if is_one { "isn’t" } else { "aren’t" };
    Some(format!("{work} {is} pushed, so it stays"))
}

/// "2.1 GB", "21 GB".
pub(super) fn gigabytes(bytes: u64) -> String {
    let tenths = (bytes as f64 / f64::from(1 << 30) * 10.0).round() as u64;
    match (tenths / 10, tenths % 10) {
        (0, 0) => "less than 0.1 GB".to_owned(),
        (whole, _) if whole >= 10 => format!("{} GB", (tenths + 5) / 10),
        (whole, 0) => format!("{whole} GB"),
        (whole, tenth) => format!("{whole}.{tenth} GB"),
    }
}

pub(super) fn of_memory(mib: u64) -> String {
    format!("{} of memory", gigabytes(mib << 20))
}

/// Over what a sandbox needs before it can start: the first the person has at
/// all, or the first of `repository`. Nothing is left to do once it is
/// `ready`.
pub(crate) fn first_sandbox(repository: Option<&str>, ready: bool) -> String {
    let of = match repository {
        None => "Your first sandbox".to_owned(),
        Some(repository) => format!("First sandbox for {repository}"),
    };
    match ready {
        true => format!("{of}. The next one starts without this"),
        false => of,
    }
}

pub(crate) const A_SIGN_IN_OF_THEIR_OWN: &str = "Sandboxes get a sign-in of their own";

/// The same where they get the one a computer has already.
pub(crate) fn have_the_one_of(this: wire::ThisComputer) -> String {
    format!("Sandboxes get {}’s sign-in", this.within)
}

/// What Sign In does then.
pub(super) fn shares_the_one_of(this: wire::ThisComputer) -> String {
    format!("Sign In shares {}’s own", this.within)
}

/// When a person can sign in on a sandbox, after why they can't now.
pub(crate) fn sign_in_waits(why: &Why) -> &'static str {
    match why {
        Why::NoProvider => "You can sign in once sandboxes have somewhere to run",
        Why::GettingReady => "You can sign in once sandboxes are ready",
        _ => "You can sign in once a sandbox can start again",
    }
}

pub(crate) const SIGNED_IN: &str = "Signed in";
pub(crate) const SIGNED_OUT: &str = "Signed out";
pub(crate) const REACHES_ALL: &str = "Signed in. Reaches all your repositories";
pub(crate) const AGENTS_READ_THEM: &str = "Agents will be able to read them";
pub(crate) const NONE_PICKED: &str = "None picked";

pub(crate) fn to_clone(repository: &str) -> String {
    format!("To clone {repository} and push to it")
}

pub(super) fn has_no_env(repository: &str) -> String {
    format!("amux has no `.env` for {repository}. If it needs one,")
}

pub(crate) const TO_LIST_CLONE_AND_PUSH: &str = "To list your repositories, clone and push";
pub(crate) const AFTER_GITHUB: &str = "After you sign in to GitHub";
pub(crate) const AGENT_WORKS_ON_IT: &str = "What the agent works on";
pub(crate) const LOOKING_ON_GITHUB: &str = "Looking on GitHub…";
pub(crate) const TO_LIST_THEM: &str = "Sign in to GitHub to list your repositories, or type one.";
pub(crate) const GITHUB_ASKED_TOO_OFTEN: &str =
    "GitHub was asked too often, and answers again within the hour. Type a repository meanwhile.";
pub(crate) const GITHUB_IS_SILENT: &str = "GitHub doesn’t answer. Type a repository.";

/// When a repository was last pushed to: "Pushed today", "Pushed on Friday",
/// "Pushed in October".
pub(crate) fn pushed(at_ms: i64, now: &jiff::Zoned) -> String {
    let when = match days_since(at_ms, now) {
        ..=0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        days => {
            let at = jiff::Timestamp::from_millisecond(at_ms).unwrap_or_default();
            let at = at.to_zoned(now.time_zone().clone());
            let how = match days {
                2..7 => "on %A",
                // This October or the last one.
                7..300 => "in %B",
                _ => "in %B %Y",
            };
            at.strftime(how).to_string()
        }
    };
    format!("Pushed {when}")
}

pub(crate) const GIT_HAS_NOT: &str = "Files that aren’t in Git";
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

/// How many sandboxes a repository has.
pub(super) fn how_many_sandboxes(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 sandbox".to_owned()),
        count => Some(format!("{count} sandboxes")),
    }
}

/// The size a repository's new sandboxes get.
pub(super) fn new_ones_get(size: &SandboxSize) -> String {
    format!("New ones get {} GB", size.memory_gb)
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
    let outside_git: u32 = work.iter().map(|at| at.outside_git).sum();
    let mut names = work.iter().flat_map(|at| &at.first_outside_git);
    let outside_git = names.next().map(|name| match outside_git {
        ..=1 => format!("Files outside Git: {name}"),
        all => format!("Files outside Git: {name} and {} more", all - 1),
    });
    let in_git = || work.iter().filter(|at| at.outside_git == 0);
    let several = in_git().count() > 1;
    let lines = in_git().flat_map(|at| {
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
    lines.chain(outside_git).collect()
}

/// The same in a line, for a list of several sandboxes.
pub(super) fn unpushed_in_short(work: &[wire::UnpushedCount]) -> Option<String> {
    let sum = |of: fn(&wire::UnpushedCount) -> u32| work.iter().map(of).sum::<u32>();
    let parts = [
        (sum(|at| at.commits), "commit", "commits"),
        (sum(|at| at.changed_files), "changed file", "changed files"),
        (sum(|at| at.stashes), "stash", "stashes"),
    ];
    let parts = parts.into_iter().filter(|(count, ..)| *count > 0);
    let mut parts: Vec<_> = parts
        .map(|(count, one, many)| counted(count, one, many))
        .collect();
    if work.iter().any(|at| at.is_unknown) {
        parts.push("something Git couldn’t read".to_owned());
    }
    if work.iter().any(|at| at.has_files_outside_git) {
        parts.push("files outside Git".to_owned());
    }
    (!parts.is_empty()).then(|| parts.join(", "))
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
        1 => format!("{here} has 1 sandbox. It and its chats will be deleted too."),
        count => format!("{here} has {count} sandboxes. They and their chats will be deleted too."),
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

pub(crate) const CHECKING: &str = "Checking for work that isn’t pushed…";
pub(crate) const NOTHING_UNPUSHED: &str = "Everything in it is pushed.";
pub(crate) const LOSES: &str = "This isn’t pushed, and will be deleted with the sandbox:";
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
    Held {
        name: format!("{} key", kind.name()),
        detail: "Delete the old key there, make another, and connect again here.".to_owned(),
        url: kind.cloud().map(|cloud| cloud.key_page),
    }
}

pub(crate) fn held_file(repository_address: &str, path: &str) -> Held {
    Held {
        name: format!("{path} of {}", repository(repository_address)),
        detail: "Replace the secrets in it where each came from.".to_owned(),
        url: None,
    }
}

pub(crate) const PERSONAL: &str = "Your instructions and skills";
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
            "It’s removed from every sandbox for {}, and new ones won’t get it. The file on your \
             computer isn’t touched.",
            repository(at)
        ),
        SharedText::Instructions => {
            "They’re removed from every sandbox, and new ones won’t get them. The files on your \
             computers stay as they are."
                .to_owned()
        }
        SharedText::Skill(_) => {
            "It’s removed from every sandbox, and new ones won’t get it. The files on your \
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
    let done = format!("New sandboxes for {repository} start with this already done");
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

    /// One that nobody renews says when it ends once that is near.
    #[test]
    fn a_sign_in_says_whose_it_is_and_what_becomes_of_it() {
        const DAY: i64 = 24 * 60 * 60 * 1000;
        let (ada, atlas) = (Some("ada@example.com"), Some("atlas"));
        for (program, account, ends_in, renewed_by, expected) in [
            ("claude", None, Some(365), None, "Signed in"),
            ("github", Some("ada"), None, None, "Signed in as ada"),
            (
                "codex",
                ada,
                Some(9),
                atlas,
                "Signed in · ada@example.com, renewed by atlas",
            ),
            (
                "codex",
                ada,
                Some(9),
                None,
                "Signed in · ada@example.com, ends in 9 days",
            ),
            ("codex", None, Some(1), None, "Signed in, ends in 1 day"),
        ] {
            let at = wire::ProgramSignInStatus {
                program: program.to_owned(),
                account: account.map(str::to_owned),
                ends_at_ms: ends_in.map(|days| 1_000 + days * DAY),
                works: true,
                ..Default::default()
            };
            assert_eq!(signed_in(&at, renewed_by, 1_000), expected);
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
                "This Mac has 7 sandboxes. They and their chats will be deleted too.",
                "Work in 2 of them isn’t pushed: Upgrade to Next 17, Tax rules for Norway.",
            ]
        );
        assert_eq!(
            go_with_amux(false, 1, &[], &["Resize the photos"]),
            [
                "This computer has 1 sandbox. It and its chats will be deleted too.",
                "amux couldn’t look inside Resize the photos, so there may be work that isn’t \
                 pushed.",
            ]
        );
        assert!(go_with_amux(true, 0, &[], &[]).is_empty());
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

        let outside = |folder: &str, names: &[&str], more| wire::UnpushedWork {
            folder: folder.into(),
            outside_git: names.len() as u32 + more,
            first_outside_git: names.iter().map(|name| (*name).to_owned()).collect(),
            ..Default::default()
        };
        let one = outside("/work", &["report.md"], 0);
        let home = outside("/root", &["notes.md"], 1);
        assert_eq!(
            unpushed(std::slice::from_ref(&one)),
            ["Files outside Git: report.md"]
        );
        // Those of one repository need not say where they are.
        let shop = wire::UnpushedWork {
            folder: "/work/shop".into(),
            changed_files: 1,
            ..Default::default()
        };
        assert_eq!(
            unpushed(&[shop, one, home]),
            ["1 changed file", "Files outside Git: report.md and 2 more"]
        );
    }

    #[test]
    fn what_turning_a_computer_off_loses_is_counted() {
        let of = turning_off_deletes;
        assert_eq!(of(0, 3, 0), "It has none now.");
        assert_eq!(
            of(7, 38, 2),
            "This deletes its 7 sandboxes and their chats, and frees 38 GB. Work in 2 of them \
             isn’t pushed:"
        );
        assert_eq!(
            of(1, 0, 0),
            "This deletes its sandbox and its chats. Unpushed work in it is deleted too."
        );
        let work = wire::UnpushedCount {
            changed_files: 2,
            commits: 4,
            ..Default::default()
        };
        assert_eq!(
            unpushed_in_short(std::slice::from_ref(&work)).as_deref(),
            Some("4 commits, 2 changed files")
        );
        assert_eq!(unpushed_in_short(&[]), None);
        let outside = wire::UnpushedCount {
            has_files_outside_git: true,
            ..Default::default()
        };
        assert_eq!(
            unpushed_in_short(&[work, outside]).as_deref(),
            Some("4 commits, 2 changed files, files outside Git")
        );
    }

    #[test]
    fn since_when_a_sandbox_has_been_left_alone_and_until_when_it_stays() {
        const DAY: i64 = 24 * 60 * 60 * 1000;
        let now: jiff::Zoned = "2026-12-29T12:00[UTC]".parse().unwrap();
        let ago = |days: i64| now.timestamp().as_millisecond() - days * DAY;
        let since = |days| since_or_so_long(ago(days), &now);
        assert_eq!(
            [0, 1, 2, 13, 14, 25].map(since),
            [
                "1 min",
                "since yesterday",
                "2 days",
                "13 days",
                "2 weeks",
                "3 weeks"
            ]
        );
        let today = |minutes: i64| since_or_so_long(ago(0) - minutes * 60_000, &now);
        assert_eq!([59, 60, 300].map(today), ["59 min", "1 hour", "5 hours"]);
        assert_eq!(
            [0, 1, 63].map(|days| so_old(ago(days), &now)),
            ["made today", "1 day old", "9 weeks old"]
        );
        let goes = |days: i64, ms| goes_in(ago(-days) + ms, &now);
        assert_eq!(
            [goes(5, 0), goes(4, 1), goes(1, 0), goes(0, 0), goes(-3, 0)],
            [
                "goes in 5 days",
                "goes in 5 days",
                "goes in 1 day",
                "goes today",
                "goes today"
            ]
        );
        let work = |commits, changed_files, is_unknown| {
            stays(&[wire::UnpushedCount {
                commits,
                changed_files,
                is_unknown,
                ..Default::default()
            }])
            .unwrap_or_default()
        };
        assert_eq!(work(3, 0, false), "3 commits aren’t pushed, so it stays");
        assert_eq!(work(1, 0, false), "1 commit isn’t pushed, so it stays");
        assert_eq!(
            work(1, 1, false),
            "1 commit, 1 changed file aren’t pushed, so it stays"
        );
        assert_eq!(
            work(0, 0, true),
            "something Git couldn’t read isn’t pushed, so it stays"
        );
        assert_eq!(work(0, 0, false), "");
    }

    #[test]
    fn how_much_is_said_to_the_tenth_while_that_says_something() {
        const MIB: u64 = 1 << 20;
        let said = [2150 * MIB, 4096 * MIB, 21_300 * MIB, 10_200 * MIB, 3 * MIB].map(gigabytes);
        assert_eq!(
            said,
            ["2.1 GB", "4 GB", "21 GB", "10 GB", "less than 0.1 GB"]
        );
    }
}
