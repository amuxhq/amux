//! The person's own computers as places for sandboxes: what each can do, as it
//! says on its own entry, and the sheet that sets one up, changes what its
//! sandboxes have, or turns them off.

use vm_core::{Amounts, administrators_command};
use wire::sandboxes_on_host::Standing;
use wire::{ByteKey, HostEntry, Platform, RootAccess, RootAnswer, SandboxPower, SandboxesOnHost};

use super::once::ONCE_DOWNLOADED;
use super::view::{Amount, SheetField};
use super::{
    Known, ProviderKind, ProviderRow, SandboxSheet, Sandboxes, SandboxesAct, SizeChoice, words,
};
use crate::kit::{Cx, Edit, Field, Outcome, ProfileId, Told};
use crate::{Button, Offer, Why};

const MEMORY_GB: [u32; 17] = [
    2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512,
];
const DISK_GB: [u32; 14] = [
    20, 30, 50, 70, 100, 150, 200, 300, 400, 500, 750, 1000, 1500, 2000,
];

/// A computer's sheet, up over whatever is on screen.
pub(super) struct Choosing {
    pub(super) host: Vec<u8>,
    /// They are on: this changes them.
    pub(super) changes: bool,
    /// What was picked, and otherwise what is suggested or had.
    pub(super) memory_gb: Option<u32>,
    pub(super) disk_gb: Option<u32>,
    password: Field,
    /// The command for its administrator went to whoever that is.
    pub(super) copied: bool,
    stage: Stage,
}

/// Without the password.
impl std::fmt::Debug for Choosing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (f.debug_struct("Choosing").field("changes", &self.changes))
            .field("stage", &self.stage)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
enum Stage {
    Choosing,
    SettingUp(Outcome<wire::SetUpSandboxesResponse>),
    Changing(Outcome<wire::ChangeSandboxesResponse>),
    /// Root let it begin. It is listed here in a moment.
    Begun {
        /// Why it could not be set up the time before.
        failed_before: String,
        seen: bool,
    },
    WrongPassword,
    Failed(String),
}

/// What a computer of the person's says of itself, this one among them.
pub(super) fn said(host: &HostEntry) -> Option<&SandboxesOnHost> {
    host.sandboxes.as_ref().filter(|_| is_theirs(host))
}

fn is_theirs(host: &HostEntry) -> bool {
    (host.here() || host.trusted().is_some()) && !host.is_sandbox()
}

/// Whether a computer just paired could still say that it can run them.
pub(crate) fn may_yet_say(profile: &ProfileId, host: &[u8], told: &Told) -> bool {
    let Some(fleet) = Known::of(profile, told).and_then(|known| known.fleet) else {
        return false;
    };
    let host = fleet.host(host);
    host.is_none_or(|host| host.platform() == Platform::Linux && host.sandboxes.is_none())
}

/// That a computer can run sandboxes, and the button that has it do so: where
/// it was just set up or added, and on its own page.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CanRun {
    pub title: String,
    pub detail: String,
    pub set_up: Button,
}

/// None where that can't be done, or somebody has.
pub(crate) fn can_run(profile: &ProfileId, host: &[u8], told: &Told) -> Option<CanRun> {
    let known = Known::of(profile, told)?;
    let host = known.fleet?.host(host)?;
    let can = matches!(said(host)?.standing, Some(Standing::Offered(_)));
    let set_up = SandboxesAct::SetUpOnDevice(ByteKey(host.host_id().to_vec()));
    let there = if host.here() { "here" } else { "there" };
    can.then(|| CanRun {
        title: format!(
            "{} can run sandboxes too",
            known.computer(host.host_id(), true)
        ),
        detail: format!("Give an agent a machine of its own {there}"),
        set_up: Button {
            label: "Set Up".to_owned(),
            act: super::ready(profile, set_up),
        },
    })
}

/// What becomes of the sandboxes on a device that is unpaired.
pub(crate) fn stay_on(profile: &ProfileId, host: &[u8], told: &Told) -> Option<String> {
    match Known::of(profile, told)?.count_on(host) {
        0 => None,
        1 => Some("Your sandbox stays on it.".to_owned()),
        count => Some(format!("Your {count} sandboxes stay on it.")),
    }
}

fn amounts(said: &SandboxesOnHost) -> Option<Amounts> {
    let (memory_gb, disk_gb) = match said.standing.as_ref()? {
        Standing::Offered(at) => (at.memory_gb, at.disk_gb),
        Standing::Held(at) => (at.memory_gb, at.disk_gb),
        Standing::Cannot(_) | Standing::HeldFor(_) => return None,
    };
    Some(Amounts { memory_gb, disk_gb })
}

/// How a computer getting ready is doing, for its row.
pub(super) fn getting_ready(held: &wire::SandboxesHeld) -> Option<String> {
    held.getting_ready
        .then(|| match (&*held.problem, held.downloaded_percent) {
            ("", Some(100)) => format!("Getting ready · {ONCE_DOWNLOADED}"),
            ("", Some(done)) => format!("Getting ready · {done}% downloaded"),
            ("", None) => "Getting ready".to_owned(),
            (problem, _) => format!("Trying again: {problem}"),
        })
}

impl Choosing {
    pub(super) fn of(host: Vec<u8>, changes: bool) -> Self {
        Self {
            host,
            changes,
            memory_gb: None,
            disk_gb: None,
            password: Field::default(),
            copied: false,
            stage: Stage::Choosing,
        }
    }

    fn chosen(&self, said: &SandboxesOnHost) -> Option<Amounts> {
        let usual = amounts(said)?;
        Some(Amounts {
            memory_gb: self.memory_gb.unwrap_or(usual.memory_gb),
            disk_gb: self.disk_gb.unwrap_or(usual.disk_gb),
        })
    }

    pub(super) fn waits(&self) -> bool {
        matches!(
            self.stage,
            Stage::Choosing | Stage::WrongPassword | Stage::Failed(_)
        )
    }

    pub(super) fn send(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let told = cx.told();
        let fleet = told.fleet_so_far(profile);
        let said = fleet
            .and_then(|fleet| fleet.host(&self.host))
            .and_then(said);
        let Some((said, to)) = said.and_then(|said| Some((said, self.chosen(said)?))) else {
            return;
        };
        if !self.waits() {
            return;
        }
        let asks = asks_a_password(said);
        let password = asks.then(|| self.password.words().text.clone());
        if password.as_ref().is_some_and(String::is_empty) {
            return;
        }
        let Amounts { memory_gb, disk_gb } = to;
        self.stage = if self.changes {
            let change = wire::ChangeSandboxesRequest { memory_gb, disk_gb };
            Stage::Changing(cx.host(profile, &self.host).change(change))
        } else {
            let set_up = wire::SetUpSandboxesRequest {
                memory_gb,
                disk_gb,
                password,
            };
            Stage::SettingUp(cx.host(profile, &self.host).change(set_up))
        };
        self.password.clear();
    }

    pub(super) fn typed(&mut self, edit: Edit) {
        self.password.edit(edit);
    }

    pub(super) fn settle(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> Option<Done> {
        let begun = |host: &[u8], cx: &Cx<'_>| Stage::Begun {
            failed_before: failed(profile, host, cx.told()).unwrap_or_default(),
            seen: false,
        };
        match &mut self.stage {
            Stage::SettingUp(asked) => {
                let came = cx.heard(asked)?;
                self.stage = match came.map(|answer| answer.outcome()) {
                    Ok(RootAnswer::Started) => begun(&self.host, cx),
                    Ok(RootAnswer::WrongPassword) => Stage::WrongPassword,
                    // It says itself, now, that somebody else has to.
                    Ok(_) => Stage::Choosing,
                    Err(why) => Stage::Failed(why.to_string()),
                };
                // Whoever gives a computer their password has said whose it is.
                return matches!(self.stage, Stage::Begun { .. }).then_some(Done::Begun);
            }
            Stage::Changing(asked) => {
                let came = cx.heard(asked)?;
                if let Err(why) = came {
                    self.stage = Stage::Failed(why.to_string());
                    return None;
                }
                return Some(Done::PutAway);
            }
            _ => {}
        }
        let known = Known::of(profile, cx.told())?;
        if self.changes {
            return None;
        }
        if known.provider(&self.host).is_some() {
            return Some(Done::SetUp);
        }
        let held = known.held(&self.host).is_some();
        match &mut self.stage {
            Stage::Begun { seen, .. } if held => *seen = true,
            Stage::Begun {
                failed_before,
                seen,
            } => {
                let failed = failed(profile, &self.host, cx.told());
                if let Some(why) = failed.filter(|why| *seen || why != failed_before) {
                    self.stage = Stage::Failed(format!("Couldn’t be set up: {why}"));
                }
            }
            _ if held && self.copied => self.stage = begun(&self.host, cx),
            // Set up from elsewhere, and nobody here has said whose it is.
            _ if held => return Some(Done::PutAway),
            _ => {}
        }
        None
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Done {
    /// Root let it begin, and it is about to be listed.
    Begun,
    SetUp,
    PutAway,
}

/// Why it could not be set up, the last time somebody tried.
fn failed(profile: &ProfileId, host: &[u8], told: &Told) -> Option<String> {
    let fleet = told.fleet_so_far(profile)?;
    match said(fleet.host(host)?)?.standing.as_ref()? {
        Standing::Offered(at) => Some(at.failed.clone()).filter(|why| !why.is_empty()),
        _ => None,
    }
}

impl<'a> Known<'a> {
    /// How sandboxes are on a computer, once they are.
    pub(super) fn held(self, host: &[u8]) -> Option<&'a wire::SandboxesHeld> {
        match said(self.fleet?.host(host)?)?.standing.as_ref()? {
            Standing::Held(held) => Some(held),
            _ => None,
        }
    }

    /// Whatever a sandbox can be asked to run on, connected or about to be, in
    /// the order it is listed: this computer and the person's others, and then
    /// the companies.
    pub(crate) fn places(self) -> Vec<Vec<u8>> {
        let hosts = self.fleet.into_iter().flat_map(|fleet| fleet.hosts());
        let can = hosts.filter(|host| {
            let standing = said(host).and_then(|said| said.standing.as_ref());
            let can = matches!(standing, Some(Standing::Offered(_) | Standing::Held(_)));
            can || self.provider(host.host_id()).is_some()
        });
        let mut computers: Vec<_> = can
            .map(|host| {
                (
                    !host.here(),
                    host.name().to_lowercase(),
                    host.host_id().to_vec(),
                )
            })
            .collect();
        computers.sort();
        let clouds = wire::clouds::CLOUDS.iter().flat_map(|cloud| {
            let held = self.said.providers.iter();
            held.filter(|at| at.kind() == cloud.kind)
        });
        (computers.into_iter().map(|(.., id)| id))
            .chain(clouds.map(|at| at.sandbox_provider_id.clone()))
            .collect()
    }

    /// What a person is told before the company `provider` is disconnected.
    pub(super) fn stay_when_disconnected(self, provider: &[u8]) -> String {
        let company = self.kind(provider).map_or("", ProviderKind::company);
        words::you_still_pay(self.count_on(provider), company)
    }

    /// How many sandboxes a provider has.
    pub(crate) fn count_on(self, provider: &[u8]) -> usize {
        let all = self.said.sandboxes.iter();
        all.filter(|one| one.sandbox_provider_id == provider && one.power() != SandboxPower::Gone)
            .count()
    }
}

fn asks_a_password(said: &SandboxesOnHost) -> bool {
    matches!(&said.standing, Some(Standing::Offered(at)) if at.root() == RootAccess::Password)
}

/// The command for a computer's administrator, where one is needed.
fn command(said: &SandboxesOnHost, to: Amounts) -> Option<String> {
    let needed = matches!(&said.standing, Some(Standing::Offered(at)) if at.root() == RootAccess::Administrator);
    needed.then(|| administrators_command(&said.account, to))
}

/// What can be picked, with what is chosen among it.
fn choices(
    of: impl IntoIterator<Item = u32>,
    least: u32,
    most: u32,
    chosen: u32,
    pick: impl Fn(u32) -> Offer,
) -> Vec<SizeChoice> {
    let mut all: Vec<u32> = of
        .into_iter()
        .filter(|gb| (least..=most).contains(gb))
        .chain([chosen])
        .collect();
    all.sort_unstable();
    all.dedup();
    all.into_iter()
        .map(|gb| SizeChoice {
            name: format!("{gb} GB"),
            chosen: gb == chosen,
            pick: pick(gb),
        })
        .collect()
}

impl Sandboxes {
    /// A button for something a computer itself does.
    fn there(
        &self,
        profile: &ProfileId,
        host: &HostEntry,
        label: &str,
        act: SandboxesAct,
    ) -> Button {
        match host.reachable() {
            true => self.button(profile, label, act),
            false => Button {
                label: label.to_owned(),
                act: Offer::Disabled(Why::OutOfReach),
            },
        }
    }

    /// The person's own computers, this one first, and after the others those
    /// that can't.
    pub(super) fn computers(&self, profile: &ProfileId, known: Known<'_>) -> Vec<ProviderRow> {
        let hosts = known.fleet.into_iter().flat_map(|fleet| fleet.hosts());
        let mut rows: Vec<_> = hosts
            .filter(|host| is_theirs(host))
            .filter_map(|host| Some((host.here(), self.computer(profile, known, host)?)))
            .collect();
        // One of theirs that is unpaired is known by its sandboxes still.
        let gone = known.said.providers.iter().filter(|at| {
            at.kind() == wire::SandboxProviderKind::Device
                && !rows
                    .iter()
                    .any(|(_, row)| row.provider.0 == at.sandbox_provider_id)
        });
        let gone: Vec<_> = gone
            .map(|at| {
                let name = known.provider_name(&at.sandbox_provider_id);
                let line = words::free(&name, Platform::Unspecified);
                let row = ProviderRow {
                    computer: Some(Platform::Linux),
                    notice: known.provider_notice(profile, &at.sandbox_provider_id, self),
                    ..ProviderRow::new(at.sandbox_provider_id.clone(), name, line)
                };
                (false, row)
            })
            .collect();
        rows.extend(gone);
        rows.sort_by_key(|(here, row)| (!here, row.cannot, row.name.to_lowercase()));
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// On the computer's own page, what its row among the providers says of it.
    pub(crate) fn on_its_page(
        &self,
        profile: &ProfileId,
        host: &HostEntry,
        told: &Told,
    ) -> Option<CanRun> {
        let Some(Standing::Offered(_)) = said(host)?.standing else {
            return None;
        };
        let known = Known::of(profile, told)?;
        let row = self.computer(profile, known, host)?;
        Some(CanRun {
            title: format!("{} can run sandboxes", known.computer(host.host_id(), true)),
            detail: row.line,
            set_up: row.button?,
        })
    }

    /// None for one that has not said yet whether it can.
    fn computer(
        &self,
        profile: &ProfileId,
        known: Known<'_>,
        host: &HostEntry,
    ) -> Option<ProviderRow> {
        let id = || ByteKey(host.host_id().to_vec());
        let listed = known.provider(host.host_id()).is_some();
        let mut it = ProviderRow {
            computer: Some(host.platform()),
            notice: known.provider_notice(profile, host.host_id(), self),
            ..ProviderRow::new(
                host.host_id().to_vec(),
                known.provider_name(host.host_id()),
                words::free(&known.computer(host.host_id(), false), host.platform()),
            )
        };
        let there = |label: &str, act| Some(self.there(profile, host, label, act));
        match said(host).and_then(|said| said.standing.as_ref()) {
            None if host.platform() == Platform::Windows => {
                (it.line, it.cannot) = (words::NOT_ON_WINDOWS.to_owned(), true);
            }
            // It is one of them, and out of reach.
            None if listed => {}
            None => return None,
            Some(Standing::Offered(at)) if at.failed.is_empty() => {
                it.button = there("Set Up", SandboxesAct::SetUpOnDevice(id()));
            }
            Some(Standing::Offered(at)) => {
                (it.line, it.failed) = (format!("Couldn’t be set up: {}", at.failed), true);
                it.button = there("Try Again", SandboxesAct::SetUpOnDevice(id()));
            }
            Some(Standing::Cannot(why)) => (it.line, it.cannot) = (why.clone(), true),
            Some(Standing::HeldFor(account)) => {
                it.line =
                    format!("Runs sandboxes for {account} already, and can’t for two accounts");
                it.cannot = true;
            }
            // What it holds is shared once somebody says whose it is.
            Some(Standing::Held(_)) if !listed && !host.here() => {
                let yours = SandboxesAct::Yours {
                    device: id(),
                    yours: true,
                };
                it.line = "Runs sandboxes already".to_owned();
                it.button = Some(self.button(profile, "It’s Mine", yours));
            }
            Some(Standing::Held(held)) => self.holds(profile, known, host, held, &mut it),
        }
        Some(it)
    }

    /// How a computer that sandboxes run on stands, and what there is to do
    /// with it.
    fn holds(
        &self,
        profile: &ProfileId,
        known: Known<'_>,
        host: &HostEntry,
        held: &wire::SandboxesHeld,
        it: &mut ProviderRow,
    ) {
        let preparing = getting_ready(held).filter(|_| host.reachable());
        it.at_work = preparing.is_some();
        if it.at_work {
            // Its line says so.
            it.notice = None;
        }
        it.line = preparing.unwrap_or_else(|| {
            let used = format!("{} of {} GB in use", held.used_memory_gb, held.memory_gb);
            match held.awake {
                0 => "None is awake now".to_owned(),
                awake => format!("{used} · {awake} awake"),
            }
        });
        if held.by_administrator {
            it.note = Some(format!(
                "Set up by an administrator of {}, who can change it or turn it off.",
                known.computer(host.host_id(), false)
            ));
            return;
        }
        let id = || it.provider.clone();
        it.menu = [
            ("Change Memory or Disk…", SandboxesAct::ChangeOnDevice(id())),
            ("Turn Off…", SandboxesAct::TurnOffOnDevice(id())),
        ]
        .map(|(label, act)| self.there(profile, host, label, act))
        .into();
    }

    /// Fills the sheet that sets a computer up or changes it.
    pub(super) fn device_sheet(
        &self,
        profile: &ProfileId,
        known: Known<'_>,
        it: &Choosing,
        host: &HostEntry,
        sheet: &mut SandboxSheet,
    ) -> Option<()> {
        let said = said(host)?;
        let name = &*known.computer(host.host_id(), false);
        let title = known.provider_name(host.host_id());
        let to = it.chosen(said)?;
        let button = |label: &str, act| self.button(profile, label, act);
        let give = |act| match it.waits() {
            true => button("", act).act,
            false => Offer::Disabled(Why::Working),
        };
        let held = match &said.standing {
            Some(Standing::Held(held)) => Some(held),
            _ => None,
        };
        match it.changes {
            true => {
                sheet.title = format!("Sandboxes on {title}");
                let off = SandboxesAct::TurnOffOnDevice(ByteKey(host.host_id().to_vec()));
                sheet.aside = Some(self.there(profile, host, "Turn Off…", off));
            }
            false => {
                sheet.title = format!("Set Up {title}");
                let what = words::set_up_on(name, host.here(), host.platform());
                sheet.words.push(what);
                sheet.foot =
                    (host.platform() == Platform::Macos).then(|| words::DOWNLOADS.to_owned());
            }
        }
        let memory_said = match held {
            None => "Sandboxes take what they use, up to this between them".to_owned(),
            Some(held) if held.awake == 0 => "None is awake now".to_owned(),
            Some(held) => format!(
                "{} GB in use by {} that {} awake",
                held.used_memory_gb,
                held.awake,
                if held.awake == 1 { "is" } else { "are" }
            ),
        };
        let disk_said = match held {
            None => format!("Used only as they fill. {} GB free", said.free_disk_gb),
            Some(held) => format!(
                "{} GB in use. {} GB free",
                held.used_disk_gb, said.free_disk_gb
            ),
        };
        let used = held.map_or(0, |held| held.used_disk_gb);
        // Some is left for the computer itself.
        let most_disk = used + said.free_disk_gb.saturating_sub(10);
        sheet.amounts = vec![
            Amount {
                name: "Memory".to_owned(),
                said: memory_said,
                choices: choices(MEMORY_GB, 2, said.most_memory_gb, to.memory_gb, |gb| {
                    give(SandboxesAct::GiveMemory(gb))
                }),
            },
            Amount {
                name: "Disk".to_owned(),
                said: disk_said,
                choices: choices(DISK_GB, used.max(20), most_disk, to.disk_gb, |gb| {
                    give(SandboxesAct::GiveDisk(gb))
                }),
            },
        ];
        if !it.changes
            && let Some(command) = command(said, to)
        {
            sheet.command_words = Some(format!(
                "{} isn’t an administrator on {name}. Somebody who is runs this there, once. \
                 Copying it says {name} is yours, and gives it your sandboxes’ sign-ins and keys.",
                said.account
            ));
            sheet.command = Some(command);
            sheet.working = Some(format!("Waiting for {name}. You can close this."));
            sheet
                .buttons
                .push(button("Copy Command", SandboxesAct::CopyCommand));
            sheet.put_away.label = "Close".to_owned();
            return Some(());
        }
        let asks = !it.changes && asks_a_password(said);
        sheet.field = (asks && it.waits()).then(|| SheetField {
            label: format!("{}’s password on {name}", said.account),
            given: it.password.given(),
            secret: true,
            note: Some("Asked once. amux doesn’t keep it.".to_owned()),
            hint: None,
        });
        match &it.stage {
            Stage::Choosing => {}
            Stage::Changing(_) => sheet.working = Some("Changing it…".to_owned()),
            Stage::SettingUp(_) | Stage::Begun { .. } => {
                sheet.working = Some("Setting up…".to_owned())
            }
            Stage::WrongPassword => sheet.problem = Some("That password isn’t right.".to_owned()),
            Stage::Failed(why) => sheet.problem = Some(why.clone()),
        }
        if matches!(it.stage, Stage::Begun { .. }) {
            // It goes on by itself, whether this is up or not.
            sheet.put_away.label = "Close".to_owned();
        }
        let label = if it.changes { "Change" } else { "Set Up" };
        let nothing_new = it.changes && Some(to) == amounts(said);
        let why = match () {
            () if !it.waits() => Some(Why::Working),
            () if !host.reachable() => Some(Why::OutOfReach),
            () if nothing_new => Some(Why::NothingWritten),
            () if asks && it.password.words().text.is_empty() => Some(Why::NothingWritten),
            () => None,
        };
        sheet.buttons.push(match why {
            Some(why) => Button {
                label: label.to_owned(),
                act: Offer::Disabled(why),
            },
            None => button(label, SandboxesAct::SendOnDevice),
        });
        Some(())
    }
}
