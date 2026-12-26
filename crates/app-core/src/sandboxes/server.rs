//! The person's own servers as places for sandboxes: what each can do, as it
//! says on its own entry, and the sheet that sets one up, changes what its
//! sandboxes have, or turns them off.

use std::collections::BTreeMap;

use vm_core::{Amounts, SANDBOX_GB, administrators_command};
use wire::sandbox_server::Standing;
use wire::{
    ByteKey, HostEntry, Platform, RootAccess, SandboxPower, SandboxServer, SandboxTrouble,
    SetUpServerOutcome,
};

use super::view::{Amount, SheetField};
use super::{
    Known, ProviderKind, ProviderOffer, ProviderRow, SandboxButton, SandboxSheet, Sandboxes,
    SandboxesAct, SizeChoice, words,
};
use crate::kit::{Cx, Edit, Field, Outcome, ProfileId, Told};
use crate::{Offer, Why};

/// Set up for as many sandboxes as this at once, where there is the room.
const SANDBOXES: [u32; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 16, 20, 24, 32, 48, 64];
/// For a server too small for one of the usual size.
const LESS_MEMORY_GB: [u32; 4] = [2, 3, 4, 6];
const DISK_GB: [u32; 14] = [
    20, 30, 50, 70, 100, 150, 200, 300, 400, 500, 750, 1000, 1500, 2000,
];

/// A server's sheet, up over whatever is on screen.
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
    SettingUp(Outcome<wire::SetUpSandboxServerResponse>),
    Changing(Outcome<wire::ChangeSandboxServerResponse>),
    /// Root let it begin. It is listed here in a moment.
    Begun {
        /// Why it could not be set up the time before.
        failed_before: String,
        seen: bool,
    },
    WrongPassword,
    Failed(String),
}

/// What a server says of itself, while it can be asked about it.
pub(super) fn said(host: &HostEntry) -> Option<&SandboxServer> {
    let is_server = host.trusted().is_some() && !host.is_sandbox();
    host.sandbox_server.as_ref().filter(|_| is_server)
}

/// Whether a server just paired could still say that it can run them.
pub(crate) fn may_yet_say(profile: &ProfileId, host: &[u8], told: &Told) -> bool {
    let Some(fleet) = Known::of(profile, told).and_then(|known| known.fleet) else {
        return false;
    };
    let host = fleet.host(host);
    host.is_none_or(|host| host.platform() == Platform::Linux && host.sandbox_server.is_none())
}

/// Turns them on there, where that can be done and nobody has.
pub(crate) fn set_up_on(profile: &ProfileId, host: &[u8], told: &Told) -> Option<SandboxButton> {
    let known = Known::of(profile, told)?;
    let host = known.fleet?.host(host)?;
    let can = matches!(said(host)?.standing, Some(Standing::Offered(_)));
    can.then(|| SandboxButton {
        label: "Set Up".to_owned(),
        act: super::ready(
            profile,
            SandboxesAct::SetUpServer(ByteKey(host.host_id().to_vec())),
        ),
    })
}

/// What a list says of the chats that wait for a server to be ready, by
/// sandbox. How far that is, is their chat's to say.
pub(crate) fn waits(said: &wire::SubscribeSandboxesResponse) -> BTreeMap<Vec<u8>, String> {
    let waits = said.sandboxes.iter();
    let waits = waits.filter(|one| one.trouble() == SandboxTrouble::ServerGettingReady);
    let of = |one: &wire::SandboxStatus| {
        let mut providers = said.providers.iter();
        let on = providers.find(|at| at.provider_id == one.provider_id)?;
        let words = format!("Starts when {} is ready", on.label);
        Some((one.sandbox_id.clone(), words))
    };
    waits.filter_map(of).collect()
}

/// What becomes of the sandboxes on a device that is unpaired.
pub(crate) fn stay_on(profile: &ProfileId, host: &[u8], told: &Told) -> Option<String> {
    match Known::of(profile, told)?.count_on(host) {
        0 => None,
        1 => Some("Your sandbox stays on it.".to_owned()),
        count => Some(format!("Your {count} sandboxes stay on it.")),
    }
}

fn amounts(said: &SandboxServer) -> Option<Amounts> {
    let (memory_gb, disk_gb) = match said.standing.as_ref()? {
        Standing::Offered(at) => (at.memory_gb, at.disk_gb),
        Standing::Held(at) => (at.memory_gb, at.disk_gb),
        Standing::Cannot(_) | Standing::HeldFor(_) => return None,
    };
    Some(Amounts { memory_gb, disk_gb })
}

/// How a server getting ready is doing, for its row.
pub(super) fn getting_ready(held: &wire::SandboxesHeld) -> Option<String> {
    held.getting_ready
        .then(|| match (&*held.problem, held.downloaded_percent) {
            ("", Some(done)) => format!("Getting ready · {done}% downloaded"),
            ("", None) => "Getting ready".to_owned(),
            (problem, _) => format!("Trying again: {problem}"),
        })
}

fn at_once(memory_gb: u32) -> String {
    match memory_gb / SANDBOX_GB {
        0 | 1 => "One sandbox awake at a time".to_owned(),
        count => format!("{} sandboxes awake at once", words::how_many(count)),
    }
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

    fn chosen(&self, said: &SandboxServer) -> Option<Amounts> {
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
            let change = wire::ChangeSandboxServerRequest { memory_gb, disk_gb };
            Stage::Changing(cx.host(profile, &self.host).change(change))
        } else {
            let set_up = wire::SetUpSandboxServerRequest {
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
                    Ok(SetUpServerOutcome::Started) => begun(&self.host, cx),
                    Ok(SetUpServerOutcome::WrongPassword) => Stage::WrongPassword,
                    // It says itself, now, that somebody else has to.
                    Ok(_) => Stage::Choosing,
                    Err(why) => Stage::Failed(why.to_string()),
                };
                // Whoever gives a server their password has said whose it is.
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
    /// How sandboxes are on a server, once they are.
    pub(super) fn held(self, host: &[u8]) -> Option<&'a wire::SandboxesHeld> {
        match said(self.fleet?.host(host)?)?.standing.as_ref()? {
            Standing::Held(held) => Some(held),
            _ => None,
        }
    }

    /// How many sandboxes a provider has.
    pub(crate) fn count_on(self, provider: &[u8]) -> usize {
        let all = self.said.sandboxes.iter();
        all.filter(|one| one.provider_id == provider && one.power() != SandboxPower::Gone)
            .count()
    }
}

fn asks_a_password(said: &SandboxServer) -> bool {
    matches!(&said.standing, Some(Standing::Offered(at)) if at.root() == RootAccess::Password)
}

/// The command for a server's administrator, where one is needed.
fn command(said: &SandboxServer, to: Amounts) -> Option<String> {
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
    /// A button for something a server itself does.
    fn there(
        &self,
        profile: &ProfileId,
        host: &HostEntry,
        label: &str,
        act: SandboxesAct,
    ) -> SandboxButton {
        match host.reachable() {
            true => self.button(profile, label, act),
            false => SandboxButton {
                label: label.to_owned(),
                act: Offer::Disabled(Why::OutOfReach),
            },
        }
    }

    /// How a server that sandboxes run on stands, and what there is to do
    /// with it.
    pub(super) fn server_row(&self, profile: &ProfileId, known: Known<'_>, it: &mut ProviderRow) {
        it.account = ProviderKind::Server.about().to_owned();
        let host = known.fleet.and_then(|fleet| fleet.host(&it.provider.0));
        let (Some(host), Some(held)) = (host, known.held(&it.provider.0)) else {
            return;
        };
        let ready = format!(
            "{} GB of memory, {} GB of disk",
            held.memory_gb, held.disk_gb
        );
        let preparing = getting_ready(held).filter(|_| host.reachable());
        it.at_work = preparing.is_some();
        if it.at_work {
            // Its line says so.
            it.notice = None;
        }
        it.account = preparing.unwrap_or(ready);
        if held.by_administrator {
            it.note = Some(format!(
                "Set up by an administrator of {}, who can change it or turn it off.",
                it.name
            ));
            return;
        }
        let id = || it.provider.clone();
        it.menu = [
            ("Change Memory or Disk…", SandboxesAct::ChangeServer(id())),
            ("Turn Off…", SandboxesAct::TurnOffServer(id())),
        ]
        .map(|(label, act)| self.there(profile, host, label, act))
        .into();
    }

    /// The paired servers that aren't among what sandboxes run on: those that
    /// could be, and those that can't, with why.
    pub(super) fn servers(&self, profile: &ProfileId, known: Known<'_>) -> Vec<ProviderOffer> {
        let hosts = known.fleet.into_iter().flat_map(|fleet| fleet.hosts());
        let others = hosts.filter(|host| known.provider(host.host_id()).is_none());
        others
            .filter_map(|host| {
                let id = || ByteKey(host.host_id().to_vec());
                let set_up =
                    |label| self.there(profile, host, label, SandboxesAct::SetUpServer(id()));
                let (about, connect, failed) = match said(host)?.standing.as_ref()? {
                    Standing::Offered(at) if at.failed.is_empty() => {
                        let about = ProviderKind::Server.about().to_owned();
                        (about, Some(set_up("Set Up")), false)
                    }
                    Standing::Offered(at) => {
                        let about = format!("Couldn’t be set up: {}", at.failed);
                        (about, Some(set_up("Try Again")), true)
                    }
                    Standing::Cannot(why) => (format!("Can’t run sandboxes. {why}"), None, false),
                    Standing::HeldFor(account) => {
                        let about = format!(
                            "Runs sandboxes for {account} already, and can’t for two accounts"
                        );
                        (about, None, false)
                    }
                    // What it holds is shared once somebody says whose it is.
                    Standing::Held(_) => {
                        let yours = SandboxesAct::Yours {
                            device: id(),
                            yours: true,
                        };
                        let about = "Runs sandboxes already".to_owned();
                        (about, Some(self.button(profile, "It’s Mine", yours)), false)
                    }
                };
                let offered = matches!(said(host)?.standing, Some(Standing::Offered(_)));
                Some(ProviderOffer {
                    kind: ProviderKind::Server,
                    server: Some(id()),
                    name: host.name().to_owned(),
                    about,
                    connect,
                    choose: offered.then(|| format!("Set Up {}…", host.name())),
                    failed,
                })
            })
            .collect()
    }

    /// Fills the sheet that sets a server up or changes it.
    pub(super) fn server_sheet(
        &self,
        profile: &ProfileId,
        it: &Choosing,
        host: &HostEntry,
        sheet: &mut SandboxSheet,
    ) -> Option<()> {
        let said = said(host)?;
        let name = host.name();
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
        if !it.changes {
            sheet.words.push(format!(
                "Each sandbox is a machine of its own on {name}. It can’t reach {name}’s files or \
                 the network {name} is on."
            ));
        }
        sheet.title = match it.changes {
            true => format!("Change {name}"),
            false => format!("Set Up {name}"),
        };
        let awake = match held.map_or(0, |held| held.awake) {
            0 => String::new(),
            1 => ". One is awake now".to_owned(),
            count => format!(". {} are awake now", words::how_many(count)),
        };
        let whole = SANDBOXES.map(|count| count * SANDBOX_GB);
        let memory = LESS_MEMORY_GB.into_iter().chain(whole);
        let less = said.most_memory_gb < 2 * SANDBOX_GB;
        let least = if less { LESS_MEMORY_GB[0] } else { SANDBOX_GB };
        let has = held.map_or(0, |held| held.disk_gb);
        let disk_said = match held {
            Some(held) => format!(
                "{} GB used. Another {} GB is free",
                held.used_disk_gb, said.free_disk_gb
            ),
            None => format!(
                "{} GB free. Can grow later, but not shrink",
                said.free_disk_gb
            ),
        };
        // Some is left for the server itself.
        let most_disk = has + said.free_disk_gb.saturating_sub(10);
        sheet.amounts = vec![
            Amount {
                name: "Memory".to_owned(),
                said: format!("{}{awake}", at_once(to.memory_gb)),
                choices: choices(memory, least, said.most_memory_gb, to.memory_gb, |gb| {
                    give(SandboxesAct::GiveMemory(gb))
                }),
            },
            Amount {
                name: "Disk".to_owned(),
                said: disk_said,
                choices: choices(DISK_GB, has.max(20), most_disk, to.disk_gb, |gb| {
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
            Some(why) => SandboxButton {
                label: label.to_owned(),
                act: Offer::Disabled(why),
            },
            None => button(label, SandboxesAct::SendServer),
        });
        Some(())
    }
}
