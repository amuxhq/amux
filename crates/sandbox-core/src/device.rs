//! What a device does next for one sandbox.
//!
//! It asks the provider what is there, makes one call, and asks again, so
//! there is no progress to keep: a device that restarts, or another that
//! takes over, reads the same things and does the same next thing. All that
//! outlives a call is in the sandbox's shared entry ([`Entry`]): what was
//! asked for, kept before it was asked, and whether it was ever there.
//!
//! Every wait is here too. [`Device::next`] answers one thing to do, or
//! when to ask it again.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::places::Turn;
use crate::provider::{
    Facts, From, Listing, MachineName, MachineRef, Power, ProviderError, RunOutput, Size,
};

/// Milliseconds on the clock of whoever asks.
pub type Ms = u64;

/// How long between looks at a machine that is on its way to running.
const LOOK: Ms = 1_000;
/// How long a machine that was there is missing from the list before it is
/// lost. A provider may leave one out for the first seconds after it is made.
const MISSING: Ms = 10_000;
/// How long between looks at one that runs, and has not linked yet.
const LOOK_FOR_LINK: Ms = 5_000;
/// How long a machine that was told what it should be has to link before it
/// is told again.
const TELL_AGAIN: Ms = 60_000;
/// How long a machine may run and not take what it is told before that is
/// said: its disk may come after it, or its network.
const UNTOLD: Ms = 3 * 60_000;
/// How long before it is stopped, and left until the person asks again. One
/// whose disk came back empty never takes it, and would be paid for for good.
const GIVE_UP: Ms = 15 * 60_000;
/// The longest between tries of that.
const TRY_TELLING: Ms = 8_000;
/// How long a machine may run and never link before it is restarted, once.
const RESTART: Ms = 3 * 60_000;
/// How long a machine that cannot stop itself is seen at rest before a device
/// that does not want it stops it. One another device has just started is at
/// rest too, until that device has told it what it is.
const RESTED: Ms = 30_000;
/// The waits after a provider that was busy.
const FIRST_WAIT: Ms = 2_000;
const LONGEST_WAIT: Ms = 60_000;
/// How long a provider is busy before its person hears of it: most of the
/// time it passes by itself. One that says it takes no more starts for less
/// than this is only busy.
const TELL_AFTER: Ms = 60_000;

/// What is run on a machine for [`Do::Tell`], with its config on standard
/// input.
pub const APPLY: &str = "command -v amux >/dev/null \\
  || curl -fsSL https://amux.sh/install | sh -s -- --into /usr/local/bin >&2
exec amux internal sandbox apply";

/// What is run on a machine no device knows, to hear whose it is: it prints
/// what the shared list would hold of the sandbox.
pub const WHOSE: &str = "amux internal sandbox whose";

/// Whether [`APPLY`] worked, or why the machine is to be told again.
pub fn told(ran: &RunOutput) -> Result<(), ProviderError> {
    if ran.exit_code == 0 {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&ran.stderr);
    let last = said.trim().lines().last();
    Err(ProviderError::busy(
        last.unwrap_or("it could not be set up"),
    ))
}

/// What was asked of the provider for this sandbox.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Asked {
    pub name: MachineName,
    pub from: From,
    pub size: Size,
    /// The provider has had it. Not there after this, it is lost, and a new
    /// one would be another machine with none of its work.
    pub seen: bool,
}

/// The sandbox's shared entry, as far as deciding needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Entry {
    pub asked: Option<Asked>,
    /// Its machine has been handed its key and its work.
    pub told: bool,
    /// Its chat was deleted.
    pub deleted: bool,
}

/// What this device sees of the sandbox apart from its provider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Seen {
    /// Something here is waiting for it, or using it.
    pub wanted: bool,
    /// It was last heard of as at work, and may have gone to sleep since. It
    /// says how far this device has heard it: another value is news.
    pub behind: Option<Heard>,
    /// It was started on this device, which has what it is to be handed.
    pub has_task: bool,
    /// There is a link to it.
    pub linked: bool,
    /// It says it has nothing to do and may be stopped.
    pub resting: bool,
    /// It says it is at work.
    pub busy: bool,
    /// Whether it may ask to be started, where its account had no place for
    /// one more.
    pub turn: Turn,
}

/// How far a device has heard a sandbox's chats: the generation of what it
/// holds, and up to which revision.
pub type Heard = (u64, u64);

/// One thing to do. Whoever does it answers with [`Device::did`] or
/// [`Device::failed`], and asks again.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Do {
    /// Pick a machine's name and what it is to be, and keep them in the
    /// sandbox's entry.
    Name,
    /// Keep in the entry that the provider has had it.
    KeepSeen,
    List,
    Create(Asked),
    Start(MachineRef, Size),
    Stop(MachineRef),
    Delete(MachineRef),
    SetDeadline(MachineRef, Duration),
    /// Run the command that tells the machine how it should be now. With
    /// `fresh_token`, get it a new one from the account service first: it
    /// was told before and never linked, which is how a token that was ended
    /// (the person changed their password, or signed out everywhere) looks
    /// from here.
    Tell {
        id: MachineRef,
        fresh_token: bool,
    },
    /// It is deleted, and the provider does not have it: forget it.
    Forget,
}

/// What [`Device::next`] answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    Do(Do),
    /// Nothing before then, unless something changes.
    Wait(Ms),
    /// Nothing, until something changes.
    Rest,
}

/// How a [`Do`] that worked came out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    Done,
    Listed(Listing),
}

/// Where the machine is, as last seen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum View {
    #[default]
    Unknown,
    Absent,
    There(MachineRef, Power),
}

/// What became of the link to one that was taken to be running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Cut {
    #[default]
    No,
    /// Just now: it went to sleep, or its provider stopped it at its limit in
    /// the middle of its work, or somebody deleted it. It is looked at.
    Now,
    /// It was looked at, and nobody has wanted it since. The provider may
    /// have said that it ran only because it was still going down.
    Before,
}

/// What this device is in the middle of for one sandbox. All of it can be
/// lost: it is found out again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Device {
    view: View,
    doing: Option<Do>,
    not_before: Ms,
    wait: Ms,
    /// This device started it, or has news for it, and has not told it yet.
    owes: bool,
    /// This device had it started, and it has not been told since.
    started: bool,
    /// When it was last told, since it last came up.
    told_at: Option<Ms>,
    /// It took what it was told, and has not been seen running since. It may
    /// have asked to be stopped just before, and go down all the same, which
    /// its link says nothing of for half a minute.
    unsure: bool,
    /// Somebody wanted it as it was told, or has since. They let go once it
    /// takes what they have for it, which may be before it is looked at.
    used: bool,
    /// Since when it has been told and not taken it.
    untold_since: Option<Ms>,
    /// It did not take what it was told for so long that it is let go, or
    /// there is nothing to tell it that would have it linked.
    given_up: bool,
    /// When it was first seen running, since it last came up.
    up_at: Option<Ms>,
    /// It has linked since it last came up.
    has_linked: bool,
    /// The link to it, there when this device last decided.
    linked: bool,
    cut: Cut,
    /// It was started only to hear more than this.
    catching_up: Option<Heard>,
    /// It was started for that before, and linked. While this device has
    /// heard no more it would again say nothing new, so it is left asleep.
    caught_up: Option<Heard>,
    /// It is being restarted for never linking: it is let all the way down.
    restarting: bool,
    restarted: bool,
    /// Since when it has said that it rests.
    rests: Option<Ms>,
    deadline_at: Option<Ms>,
    /// Since when the list is without the machine, which was there.
    missing_since: Option<Ms>,
    trouble: Option<ProviderError>,
    /// The trouble is that it was refused to come up. That it is still down
    /// then is no news.
    of_start: bool,
    /// When a start is to be had again, where they are used up.
    starts_from: Option<Ms>,
    /// Since when it has been wanted up, with no start of it accepted.
    stuck_since: Option<Ms>,
    /// Since when its provider has been busy.
    busy_since: Option<Ms>,
}

impl Device {
    /// What stands in the way, by the provider's last answer.
    pub fn trouble(&self) -> Option<&ProviderError> {
        self.trouble.as_ref()
    }

    /// The same, as far as its person is to hear of it by now.
    pub fn trouble_to_tell(&self, now: Ms) -> Option<&ProviderError> {
        let passes = self.tells_at().is_some_and(|at| now < at);
        self.trouble.as_ref().filter(|_| !passes)
    }

    /// From when a trouble that may pass by itself is told.
    pub fn tells_at(&self) -> Option<Ms> {
        match (&self.trouble, self.given_up) {
            (Some(ProviderError::Busy { .. }), false) => {
                self.busy_since.map(|since| since + TELL_AFTER)
            }
            _ => None,
        }
    }

    /// When a start is to be had again, where they are used up.
    pub fn starts_from(&self) -> Option<Ms> {
        self.starts_from
    }

    fn in_trouble(&mut self, why: ProviderError, now: Ms) {
        self.busy_since = match &why {
            ProviderError::Busy { .. } => {
                let since = self.busy_since.or(self.stuck_since);
                Some(since.unwrap_or(now))
            }
            _ => None,
        };
        self.starts_from = match &why {
            ProviderError::StartsUsed { retry_after, .. } => {
                Some(now + retry_after.as_millis() as Ms)
            }
            _ => None,
        };
        self.of_start = false;
        self.trouble = Some(why);
    }

    fn no_trouble(&mut self) {
        self.trouble = None;
        self.of_start = false;
        self.starts_from = None;
        self.busy_since = None;
    }

    /// It never took what it was told, or was refused what it links with, and
    /// is stopped and left until [`Self::try_now`].
    pub fn given_up(&self) -> bool {
        self.given_up
    }

    /// Where the machine was when the provider last said.
    pub fn power(&self) -> Option<Power> {
        match self.view {
            View::There(_, power) => Some(power),
            View::Unknown | View::Absent => None,
        }
    }

    /// Whether it is to be up, as this device sees it: somebody asks for it,
    /// or it may have more to say of what it was at.
    pub fn wants(&self, seen: &Seen) -> bool {
        seen.wanted || seen.behind.is_some() && seen.behind != self.caught_up
    }

    /// Whether the link to it was cut and nobody has wanted it since. Where
    /// its provider still has it running, it is not coming up.
    pub fn is_cut_off(&self) -> bool {
        self.cut != Cut::No
    }

    /// Whether it was told just now, and is about to be looked at again.
    pub fn looks_again(&self) -> bool {
        self.unsure
    }

    /// Whether all it needs next is its provider's yes to one more machine;
    /// none while it has yet to look.
    pub fn is_to_start(&self, entry: &Entry, seen: Seen, facts: &Facts, now: Ms) -> Option<bool> {
        match self.decide(entry, seen, facts, now) {
            Next::Do(Do::Create(_) | Do::Start(..)) => Some(true),
            Next::Do(Do::List | Do::Name | Do::KeepSeen) => None,
            _ => Some(false),
        }
    }

    /// It waits for its turn, and this is why there is a line.
    pub fn waits_behind(&mut self, why: ProviderError) {
        self.no_trouble();
        self.trouble = Some(why);
        self.of_start = true;
    }

    /// What a machine is told has changed: it is told again, if it is up.
    pub fn has_news(&mut self) {
        self.owes = true;
    }

    /// The person asked for it again, or changed something at the provider:
    /// what waited is tried now, and what stood in the way may no longer.
    pub fn try_now(&mut self) {
        // Nothing done here finds a machine that is gone.
        if self.trouble != Some(ProviderError::Gone) {
            self.no_trouble();
        }
        self.not_before = 0;
        self.wait = 0;
        self.given_up = false;
    }

    /// Where the machine was may no longer be so: it is looked for again
    /// before anything else is done with it.
    pub fn look_again(&mut self) {
        self.view = View::Unknown;
    }

    /// What to do now. Doing nothing changes nothing, so it may be asked at
    /// any time.
    pub fn next(&mut self, entry: &Entry, seen: Seen, facts: &Facts, now: Ms) -> Next {
        if self.doing.is_some() {
            return Next::Rest;
        }
        if seen.linked {
            self.has_linked = true;
            self.restarted = false;
            self.given_up = false;
            self.caught_up = self.catching_up.take().or(self.caught_up);
        }
        if seen.linked {
            self.cut = Cut::No;
        } else if self.linked && self.power() == Some(Power::Running) {
            self.cut = Cut::Now;
        }
        self.linked = seen.linked;
        if seen.wanted && self.cut == Cut::Before {
            self.cut = Cut::No;
            self.view = View::Unknown;
        }
        self.used = self.unsure && (self.used || seen.wanted);
        if seen.wanted {
            self.catching_up = None;
            self.caught_up = None;
        }
        // Told what it should be before it came to rest: telling it again is
        // what has it take messages.
        let rests = seen.linked && seen.resting;
        if rests && self.rests.is_none() {
            self.told_at = None;
            // Another device may have woken it since this one last looked.
            self.view = View::Unknown;
        }
        self.rests = rests.then(|| self.rests.unwrap_or(now));
        let is_stuck = (self.wants(&seen) || seen.has_task)
            && !(seen.linked || self.started || self.told_at.is_some() || self.given_up);
        self.stuck_since = is_stuck.then(|| self.stuck_since.unwrap_or(now));
        let mut next = self.decide(entry, seen, facts, now);
        match self.is_to_start(entry, seen, facts, now) {
            Some(true) => match seen.turn {
                Turn::Ask => {}
                Turn::Look(from) if now < from => return Next::Wait(from),
                Turn::Look(_) => next = Next::Do(Do::List),
                Turn::Wait => return Next::Rest,
            },
            // It is up, or nobody asks for it now: what it waited for is no
            // matter any more.
            Some(false) => {
                let waited = matches!(
                    self.trouble,
                    Some(
                        ProviderError::TooManyAwake { .. }
                            | ProviderError::StartsUsed { .. }
                            | ProviderError::Busy { .. }
                    )
                );
                if waited && (self.of_start || next == Next::Rest && !self.given_up) {
                    self.no_trouble();
                }
            }
            None => {}
        }
        if let Next::Do(what) = next {
            if now < self.not_before {
                return Next::Wait(self.not_before);
            }
            if let Do::Start(..) = what
                && !seen.wanted
            {
                self.catching_up = seen.behind;
            }
            if let Do::Tell { .. } = what {
                self.used = seen.wanted;
            }
            self.doing = Some(what.clone());
            return Next::Do(what);
        }
        next
    }

    fn decide(&self, entry: &Entry, seen: Seen, facts: &Facts, now: Ms) -> Next {
        // Until it has its work only the device it was started on can hand it
        // that. Another that has heard of it, and whose person already writes
        // to it, would make a second machine with nothing to put on it, and
        // the list would keep whichever was written last.
        let wanted = match entry.told {
            true => self.wants(&seen),
            false => seen.has_task,
        };
        // One that was started is told what it is whatever becomes of the
        // want: until it knows, it does not know to sleep either.
        let wanted = wanted || self.started;
        let Some(asked) = &entry.asked else {
            return match (entry.deleted, wanted) {
                (true, _) => Next::Do(Do::Forget),
                (false, true) => Next::Do(Do::Name),
                (false, false) => Next::Rest,
            };
        };
        if entry.deleted {
            return Next::Do(match &self.view {
                View::Unknown => Do::List,
                View::Absent => Do::Forget,
                View::There(id, _) => Do::Delete(id.clone()),
            });
        }
        if seen.linked && !seen.resting {
            return match &self.view {
                View::There(id, Power::Stopping | Power::Asleep)
                    if self.unsure && (wanted || self.used) =>
                {
                    Next::Do(Do::Start(id.clone(), asked.size))
                }
                View::There(_, Power::Stopping | Power::Asleep) => {
                    self.look_after(seen, facts, now)
                }
                _ if self.unsure => Next::Do(Do::List),
                _ => self.look_after(seen, facts, now),
            };
        }
        if self.cut == Cut::Now {
            return Next::Do(Do::List);
        }
        if self.given_up {
            return match &self.view {
                View::Unknown => Next::Do(Do::List),
                View::There(_, Power::Starting) => Next::Do(Do::List),
                View::There(id, Power::Running) => Next::Do(Do::Stop(id.clone())),
                _ => Next::Rest,
            };
        }
        if !wanted {
            // One that cannot stop itself is stopped from here.
            let Some(since) = self.rests.filter(|_| facts.sleeps_itself.is_none()) else {
                return Next::Rest;
            };
            if now < since + RESTED {
                return Next::Wait(since + RESTED);
            }
            return Next::Do(match &self.view {
                View::There(id, Power::Running) => Do::Stop(id.clone()),
                _ => Do::List,
            });
        }
        match &self.view {
            View::Unknown => Next::Do(Do::List),
            View::Absent if asked.seen => Next::Rest,
            View::Absent => Next::Do(Do::Create(asked.clone())),
            View::There(..) if !asked.seen => Next::Do(Do::KeepSeen),
            View::There(_, Power::Stopping) if self.restarting => Next::Do(Do::List),
            View::There(id, Power::Asleep | Power::Stopping | Power::Broken) => {
                Next::Do(Do::Start(id.clone(), asked.size))
            }
            View::There(_, Power::Starting) => Next::Do(Do::List),
            View::There(id, Power::Running) => {
                let Some(told_at) = self.told_at else {
                    return Next::Do(Do::Tell {
                        id: id.clone(),
                        fresh_token: false,
                    });
                };
                let up_at = self.up_at.unwrap_or(told_at);
                if !self.has_linked && !self.restarted && now >= up_at + RESTART {
                    return Next::Do(Do::Stop(id.clone()));
                }
                if now >= told_at + TELL_AGAIN {
                    return Next::Do(Do::Tell {
                        id: id.clone(),
                        fresh_token: true,
                    });
                }
                Next::Do(Do::List)
            }
        }
    }

    /// What a machine that is linked and up still needs from here.
    fn look_after(&self, seen: Seen, facts: &Facts, now: Ms) -> Next {
        // A device moves the deadline only where the sandbox cannot.
        let deadline = facts
            .deadline
            .filter(|_| facts.stays_awake.is_none() && seen.busy);
        let due = deadline.map(|ahead| {
            let half = ahead.as_millis() as Ms / 2;
            self.deadline_at.map_or(0, |at| at.saturating_sub(half))
        });
        let extend = due.is_some_and(|due| due <= now);
        if !self.owes && !extend {
            return due.map_or(Next::Rest, Next::Wait);
        }
        Next::Do(match (&self.view, deadline) {
            (View::There(id, _), _) if self.owes => Do::Tell {
                id: id.clone(),
                fresh_token: false,
            },
            (View::There(id, _), Some(ahead)) => Do::SetDeadline(id.clone(), ahead),
            _ => Do::List,
        })
    }

    /// What was asked for with [`Next::Do`] worked.
    pub fn did(&mut self, entry: &Entry, facts: &Facts, done: Done, now: Ms) {
        let Some(what) = self.doing.take() else {
            return;
        };
        self.wait = 0;
        self.not_before = 0;
        // That it is there does not mean that it takes what it is told, nor
        // a list with it still down that it may come up now.
        let is_down = |listing: &Listing| {
            let asked = entry.asked.as_ref();
            let machine = asked.and_then(|asked| listing.machine(&asked.name));
            !machine.is_some_and(|it| matches!(it.power, Power::Starting | Power::Running))
        };
        let stays = match &done {
            Done::Listed(listing) => {
                self.untold_since.is_some() || self.of_start && is_down(listing)
            }
            Done::Done => false,
        };
        if !stays && !self.given_up {
            self.no_trouble();
        }
        match (what, done) {
            (Do::List, Done::Listed(listing)) => {
                self.listed(entry, &listing, now);
                // A link can outlast a short sleep, and another device may
                // wake it in that time: it is looked at again.
                if self.power() != Some(Power::Running) {
                    self.rests = self.rests.map(|_| now);
                }
            }
            (Do::Create(_) | Do::Start(..), _) => {
                self.came_up();
                self.restarting = false;
                self.owes = true;
                self.started = true;
                self.deadline_at = facts.deadline.map(|ahead| now + ahead.as_millis() as Ms);
            }
            (Do::Stop(_), _) => {
                self.restarting = !self.has_linked;
                self.restarted |= self.restarting;
                self.came_up();
            }
            (Do::Delete(_), _) => self.view = View::Unknown,
            (Do::SetDeadline(_, ahead), _) => {
                self.deadline_at = Some(now + ahead.as_millis() as Ms);
            }
            (Do::Tell { .. }, _) => {
                self.owes = false;
                self.started = false;
                self.told_at = Some(now);
                self.unsure = true;
                self.untold_since = None;
                self.not_before = now + LOOK;
            }
            (Do::Name | Do::KeepSeen | Do::Forget | Do::List, _) => {}
        }
    }

    /// What was asked for with [`Next::Do`] did not work, or no answer came.
    pub fn failed(&mut self, error: ProviderError, now: Ms) {
        let what = self.doing.take();
        // Whatever was tried may have been done: what is there is looked at
        // before anything else is.
        self.view = View::Unknown;
        if let (Some(Do::Tell { .. }), ProviderError::Busy { .. }) = (&what, &error) {
            let since = *self.untold_since.get_or_insert(now);
            // Let grow by the looks at it between, which reset the wait.
            let waited = (now - since).clamp(LOOK, TRY_TELLING);
            self.not_before = now + waited;
            if now - since >= UNTOLD {
                self.busy_since = Some(since);
                self.in_trouble(error, now);
            }
            self.given_up = now - since >= GIVE_UP;
            return;
        }
        self.wait = (self.wait * 2).clamp(FIRST_WAIT, LONGEST_WAIT);
        let error = match error {
            ProviderError::StartsUsed { retry_after, said }
                if (retry_after.as_millis() as Ms) < TELL_AFTER =>
            {
                ProviderError::Busy {
                    retry_after: Some(retry_after),
                    said,
                    quoted: true,
                }
            }
            error => error,
        };
        match &error {
            // What it was to be made from is not there. Asking again will not
            // bring that back.
            ProviderError::Gone if matches!(what, Some(Do::Create(_))) => {
                self.wait = LONGEST_WAIT;
            }
            ProviderError::Gone => {
                // Said of the machine: the list is what settles it.
                self.wait = 0;
                self.not_before = now;
                return;
            }
            ProviderError::Busy {
                retry_after: Some(after),
                ..
            }
            | ProviderError::StartsUsed {
                retry_after: after, ..
            } => self.wait = self.wait.max(after.as_millis() as Ms),
            ProviderError::SignIn { .. }
            | ProviderError::Plan { .. }
            | ProviderError::Refused { .. } => self.wait = LONGEST_WAIT,
            ProviderError::TooManyAwake { .. } | ProviderError::Busy { .. } => {}
        }
        self.not_before = now + self.wait;
        self.in_trouble(error, now);
        self.of_start = matches!(what, Some(Do::Create(_) | Do::Start(..)));
    }

    /// What it links with was refused, and is until its person does something
    /// about their account. A machine up meanwhile would be paid for and
    /// reached by nobody.
    pub fn refused(&mut self, error: ProviderError, now: Ms) {
        self.failed(error, now);
        self.given_up = true;
        self.wait = 0;
        self.not_before = now;
    }

    fn listed(&mut self, entry: &Entry, listing: &Listing, now: Ms) {
        let asked = entry.asked.as_ref();
        let Some(machine) = asked.and_then(|asked| listing.machine(&asked.name)) else {
            self.view = View::Absent;
            if asked.is_some_and(|asked| asked.seen) && !entry.deleted {
                if now < *self.missing_since.get_or_insert(now) + MISSING {
                    self.view = View::Unknown;
                    self.not_before = now + LOOK;
                    return;
                }
                self.in_trouble(ProviderError::Gone, now);
            }
            self.cut = Cut::No;
            return;
        };
        self.missing_since = None;
        self.view = View::There(machine.id.clone(), machine.power);
        match machine.power {
            Power::Running => {
                self.unsure = false;
                self.up_at.get_or_insert(now);
                if self.cut == Cut::Now {
                    self.cut = Cut::Before;
                }
                if self.told_at.is_some() {
                    self.not_before = now + LOOK_FOR_LINK;
                }
            }
            // It went down since it was told anything.
            Power::Asleep => self.went_down(),
            Power::Stopping => {
                self.went_down();
                if self.restarting {
                    self.not_before = now + LOOK;
                }
            }
            Power::Starting => self.not_before = now + LOOK,
            Power::Broken => {
                self.went_down();
                let why = ProviderError::Busy {
                    retry_after: None,
                    said: machine.said.clone(),
                    quoted: true,
                };
                self.in_trouble(why, now);
            }
        }
    }

    fn went_down(&mut self) {
        self.told_at = None;
        self.started = false;
        self.untold_since = None;
        self.up_at = None;
        self.has_linked = false;
        self.cut = Cut::No;
    }

    /// It is on its way up or down: nothing seen of it before counts.
    fn came_up(&mut self) {
        self.went_down();
        self.unsure = false;
        self.view = View::Unknown;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        cpus: 2,
        memory_gb: 4,
    };

    /// The provider still says of one that went to sleep that it runs. Its
    /// link may be gone before it was heard to rest.
    #[test]
    fn one_still_said_to_run_as_it_goes_to_sleep_is_not_coming_up() {
        let facts = Facts {
            deadline: None,
            sleeps_itself: Some("sleep".into()),
            stays_awake: None,
            links_with: None,
            idle: Duration::from_secs(10),
            memory: None,
            touch_every: None,
            counts_refused: false,
            default_size: SIZE,
            sizes: vec![SIZE],
            resizes: false,
        };
        let name = MachineName::new("a1b2c3", &[7; 16], 1);
        let entry = Entry {
            asked: Some(Asked {
                name: name.clone(),
                from: From::Base,
                size: SIZE,
                seen: true,
            }),
            told: true,
            deleted: false,
        };
        let list = |power| {
            let machine = crate::provider::Machine {
                id: MachineRef("one".into()),
                name: name.clone(),
                power,
                said: String::new(),
                made_at: None,
                asleep_since: None,
            };
            Done::Listed(Listing {
                machines: vec![machine],
                copies: Vec::new(),
            })
        };
        let up = Seen {
            linked: true,
            ..Seen::default()
        };
        let mut device = Device {
            view: View::There(MachineRef("one".into()), Power::Running),
            ..Device::default()
        };
        assert_eq!(device.next(&entry, up, &facts, 0), Next::Rest);
        let gone = Seen::default();
        assert_eq!(device.next(&entry, gone, &facts, 1_000), Next::Do(Do::List));
        device.did(&entry, &facts, list(Power::Running), 1_000);
        assert_eq!(device.next(&entry, gone, &facts, 60_000), Next::Rest);
        assert!(device.is_cut_off());
        // Somebody writes to it: it is not taken to run still.
        let wanted = Seen {
            wanted: true,
            ..gone
        };
        assert_eq!(
            device.next(&entry, wanted, &facts, 90_000),
            Next::Do(Do::List)
        );
        device.did(&entry, &facts, list(Power::Asleep), 90_000);
        assert!(!device.is_cut_off());
        let start = Next::Do(Do::Start(MachineRef("one".into()), SIZE));
        assert_eq!(device.next(&entry, wanted, &facts, 90_000), start);
    }
}
