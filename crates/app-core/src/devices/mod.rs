//! The devices a profile is paired with, and pairing another: asking one
//! and comparing a number, a code another device scans, or over SSH; the
//! asks other devices make of this one; ignoring a device, and unpairing
//! one.

pub mod adding;
mod asked;
mod asking;
pub(crate) mod code;
pub mod list;
pub mod pairing;
mod ssh;
mod view;

use std::collections::{BTreeSet, HashSet};

use asked::Asked;
use asking::{Asking, Pairing};
use code::Code;
use ssh::Ssh;
pub use view::{
    AddChoices, AddEnd, AddFailed, AddStep, AddStepView, AddTick, AddingView, AskFailed, AskView,
    CodeView, DeviceRow, DeviceTool, DevicesAround, DevicesProblem, DevicesView, FoundThere,
    ListChange, Others, PairingStage, PairingView, ReplaceRow, ReplaceView, SshOffer,
    SshQuestionView, UnpairQuestion,
};
use wire::ask_to_pair_request::Of;
use wire::to_replace::What;
use wire::{ByteKey, HostEntry, answer_ask_request};

pub use crate::Reach;
use crate::accounts::AccountsAct;
use crate::body::News;
use crate::kit::{Cx, Edit, Effect, Failure, Follow, Listening, Outcome, ProfileId, Told};
use crate::sandboxes::words::{self, Held};
use crate::sandboxes::{Known, ProviderKind, Sandboxes, sign_in_act};
use crate::{Act, Button, Device, DeviceLine, DevicePlace, NotTaken, Offer, PairEnd, Why};

/// What a person does to the device list, or with a device on it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DevicesAct {
    /// Opens a device's page.
    Open(ByteKey),
    /// Opens the way to add a device in its place.
    AddDevice,
    /// Looks through a device's own files.
    Files(ByteKey),
    /// Has a program there update itself.
    Update {
        device: ByteKey,
        program: String,
    },
    /// Copies the command a person signs a program in with there.
    CopyCommand(String),
    /// Opens the page a program is had from.
    Install(String),
    /// Opens New Agent to start one on this device.
    NewAgent(ByteKey),
    /// Asks a device on the list to pair, or opens the question it already
    /// asked this profile.
    Pair(ByteKey),
    /// Asks whichever device a code, or its link, names.
    PairByLink(String),
    /// Whether the device being paired is paired with the others too.
    PairOthers(bool),
    /// The number is the one the other device shows.
    TheyMatch,
    NotTheSame,
    TryAgain,
    /// Ends the pairing on screen: one under way is withdrawn there too.
    PutAwayPairing,
    /// Answers a device that asked this profile.
    Answer {
        token: ByteKey,
        yes: bool,
    },
    AnswerOthers {
        token: ByteKey,
        on: bool,
    },
    /// Says no, and to ask no more.
    IgnoreAsker(ByteKey),
    PutAwayAskFailed,
    ShowCode,
    CodeOthers(bool),
    CloseCode,
    Ignore(ByteKey),
    Restore(ByteKey),
    /// Lists the ignored devices too, or no longer.
    ShowIgnored(bool),
    /// Asks first.
    Unpair(ByteKey),
    UnpairOthers(bool),
    ConfirmUnpair,
    CancelUnpair,
    /// Opens the page one of the things a lost device held is replaced on.
    ReplaceHeld(u32),
    PutAwayHeld,
    /// Takes off the list a device that already unpaired this one.
    Remove(ByteKey),
    /// Asks how to add the machine SSH reaches by this name: one listed,
    /// or `user@host` typed by hand.
    Add(String),
    TargetTyped(Edit),
    /// Asks how to add the machine typed.
    AddTyped,
    ConnectsAsTyped(Edit),
    AddNameTyped(Edit),
    AddChoice {
        choice: AddChoice,
        on: bool,
    },
    /// Adds the machine as chosen.
    ConfirmAdd,
    CancelAdd,
    ReplyTyped(Edit),
    Reply,
    StopAdding,
    AddAgain,
    PutAwayAdding,
    PutAwayProblem,
}

/// A choice about a machine to add over SSH.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AddChoice {
    SignIn,
    Introduce,
    StartAtBoot,
}

#[derive(Debug, Default)]
pub struct Devices {
    /// The device whose page is open; none is the way to add one.
    open: Option<Vec<u8>>,
    pairing: Option<Pairing>,
    asked: Asked,
    code: Option<Code>,
    /// The device a finished pairing or code says it is paired with, once
    /// the list has it so too.
    stands: Option<Vec<u8>>,
    ssh: Ssh,
    unpairing: Option<Unpairing>,
    /// What a device unpaired as lost held, and only replacing takes back.
    held: Option<HeldThere>,
    changing: Vec<Changing>,
    problem: Option<(ListChange, String, NotTaken)>,
    /// What was new on the list while the person was in front of it, marked
    /// until they leave it.
    marked: BTreeSet<Vec<u8>>,
    /// The person looks at the ignored devices, until they leave the list.
    ignored: bool,
    seeing: Option<Outcome<wire::DevicesSeenResponse>>,
    /// The new devices the daemon was told were looked at.
    told_seen: BTreeSet<Vec<u8>>,
    /// The device in front is looking at its programs again.
    checking: Option<crate::kit::Asked<wire::CheckProgramsResponse>>,
    updates: Vec<Updating>,
}

#[derive(Debug)]
struct Unpairing {
    host: Vec<u8>,
    others_too: bool,
    call: Option<Outcome<wire::UnpairResponse>>,
    failed: Option<NotTaken>,
    /// The accounts sandboxes ran on, by id.
    keys: Vec<(Vec<u8>, ProviderKind)>,
}

/// What a device that was unpaired held of the person's.
#[derive(Debug)]
struct HeldThere {
    device: String,
    things: Vec<Held>,
}

/// A change to the list on its way, with the device it is of.
#[derive(Debug)]
struct Changing {
    change: ListChange,
    host: Vec<u8>,
    name: String,
    call: Call,
}

/// A program updating itself on some device.
#[derive(Debug)]
struct Updating {
    device: Vec<u8>,
    program: String,
    going: Listening<wire::UpdateProgramResponse>,
    /// Why it didn't.
    failed: Option<String>,
}

impl Updating {
    /// Whether there is nothing more to say of it.
    fn settle(&mut self, cx: &mut Cx<'_>) -> bool {
        use wire::update_program_response::State;
        if self.failed.is_some() {
            return false;
        }
        while let Some(said) = cx.next(&mut self.going) {
            match said.state {
                Some(State::Done(_)) => return true,
                Some(State::Failed(why)) => self.failed = Some(why),
                Some(State::Said(_)) | None => {}
            }
        }
        match cx.ended(&self.going) {
            // It goes on there without the call, and the device says which
            // version it has then.
            Some(Some(Failure::Unsure(_)) | None) => self.failed.is_none(),
            Some(Some(why)) => {
                self.failed.get_or_insert(why.to_string());
                false
            }
            None => false,
        }
    }
}

#[derive(Debug)]
enum Call {
    Ignored(Outcome<wire::SetIgnoredResponse>),
    Unpaired(Outcome<wire::UnpairResponse>),
}

impl Devices {
    pub fn act(&mut self, profile: &ProfileId, act: DevicesAct, cx: &mut Cx<'_>) -> Option<News> {
        match act {
            DevicesAct::Open(host) => {
                // A profile just put in front may not have its list yet;
                // settling closes a page whose device is not on it.
                let fleet = cx.told().fleet(profile);
                let unlisted =
                    matches!(fleet, crate::kit::Have::Have(fleet) if fleet.host(&host.0).is_none());
                if !unlisted {
                    // The code is on the way to add a device, which this
                    // takes the place of, as it does of a pairing that is
                    // over.
                    self.code = None;
                    let busy = matches!(&self.pairing, Some(Pairing::Asking(it)) if it.busy());
                    if !busy {
                        self.put_away_pairing(cx);
                    }
                    let check = wire::CheckProgramsRequest {};
                    self.checking = Some(cx.host(profile, &host.0).ask(check));
                    self.open = Some(host.0);
                }
            }
            DevicesAct::Update { device, program } => {
                let again = |it: &Updating| it.device == device.0 && it.program == program;
                if self
                    .updates
                    .iter()
                    .any(|it| again(it) && it.failed.is_none())
                {
                    return None;
                }
                self.updates.retain(|it| !again(it));
                let update = wire::UpdateProgramRequest {
                    program: program.clone(),
                };
                self.updates.push(Updating {
                    going: cx.host(profile, &device.0).listen(update),
                    device: device.0,
                    program,
                    failed: None,
                });
            }
            DevicesAct::CopyCommand(program) => {
                let known = wire::agents::provider(&program)?;
                cx.effect(Effect::Copy(known.sign_in_command.to_owned()));
            }
            DevicesAct::Install(program) => {
                let page = match program == words::GITHUB {
                    true => "https://cli.github.com",
                    false => wire::agents::provider(&program)?.install_url,
                };
                cx.effect(Effect::OpenUrl(page.to_owned()));
            }
            DevicesAct::AddDevice => self.open = None,
            DevicesAct::Files(host) => {
                let entry = listed(profile, &host.0, cx.told())?;
                if runs_agents(entry) {
                    let of = crate::files::FilesOf::device(profile, &host.0);
                    return Some(News::OpenFiles(of, None));
                }
            }
            DevicesAct::NewAgent(host) => {
                let fleet = cx.told().fleet(profile).newest()?;
                if starts_there(fleet, &host.0) {
                    return Some(News::NewAgentOn {
                        profile: profile.clone(),
                        host: host.0,
                    });
                }
            }
            DevicesAct::Pair(host) => self.pair(profile, host.0, cx),
            DevicesAct::PairByLink(link) => {
                let unknown = wire::Platform::Unspecified;
                let name = link_peer_name(&link).unwrap_or_default();
                let asking = Asking::new(profile, Of::Link(link), name, unknown, cx);
                self.put_away_pairing(cx);
                self.pairing = Some(Pairing::Asking(asking));
            }
            DevicesAct::PairOthers(on) => {
                if let Some(Pairing::Asking(asking)) = &mut self.pairing {
                    asking.others(on);
                }
            }
            DevicesAct::TheyMatch | DevicesAct::NotTheSame => {
                let yes = act == DevicesAct::TheyMatch;
                if let Some(Pairing::Asking(asking)) = &mut self.pairing {
                    asking.answer(profile, yes, cx);
                }
                if !yes {
                    self.put_away_pairing(cx);
                }
            }
            DevicesAct::TryAgain => {
                if let Some(Pairing::Asking(asking)) = &mut self.pairing {
                    asking.again(profile, cx);
                }
            }
            DevicesAct::PutAwayPairing => self.put_away_pairing(cx),
            DevicesAct::Answer { token, yes } => {
                let answer = match yes {
                    true => answer_ask_request::Answer::Pair(wire::PairYes::default()),
                    false => answer_ask_request::Answer::No(wire::PairNo::default()),
                };
                self.asked.answer(profile, token.0, answer, cx);
            }
            DevicesAct::AnswerOthers { token, on } => self.asked.others(token.0, on),
            DevicesAct::IgnoreAsker(token) => {
                let no = wire::PairNo { ignore: true };
                let answer = answer_ask_request::Answer::No(no);
                self.asked.answer(profile, token.0, answer, cx);
            }
            DevicesAct::PutAwayAskFailed => self.asked.put_away_failed(),
            DevicesAct::ShowCode => {
                self.open = None;
                if self.code.is_none() {
                    let introduce = true;
                    self.code = Some(Code::new(profile, introduce, cx));
                }
            }
            DevicesAct::CodeOthers(on) => {
                if let Some(code) = &mut self.code {
                    code.others(profile, on, cx);
                }
            }
            DevicesAct::CloseCode => self.code = None,
            DevicesAct::Ignore(host) => self.ignore(profile, host.0, true, cx),
            DevicesAct::Restore(host) => self.ignore(profile, host.0, false, cx),
            DevicesAct::ShowIgnored(on) => self.ignored = on,
            DevicesAct::Unpair(host) => {
                let asks =
                    (self.unpairing.as_ref()).is_none_or(|unpairing| unpairing.call.is_none());
                if asks && unpair_asked(profile, &host.0, cx.told()) {
                    self.unpairing = Some(Unpairing {
                        host: host.0,
                        others_too: true,
                        call: None,
                        failed: None,
                        keys: Vec::new(),
                    });
                }
            }
            DevicesAct::UnpairOthers(on) => {
                if let Some(unpairing) = &mut self.unpairing {
                    unpairing.others_too = on;
                }
            }
            DevicesAct::ConfirmUnpair => {
                let unpairing = self.unpairing.as_mut();
                let unpairing = unpairing.filter(|unpairing| unpairing.call.is_none())?;
                let others = unpair_others(profile, &unpairing.host, cx.told());
                let request = wire::UnpairRequest {
                    host_id: unpairing.host.clone(),
                    // With nobody else to ask about, this is everywhere: its
                    // sandboxes forget the device too.
                    others_too: unpairing.others_too || others.is_empty(),
                };
                unpairing.failed = None;
                // Gone from the list by the time it is said what it was.
                unpairing.keys = provider_kinds(profile, cx.told());
                unpairing.call = Some(cx.profile(profile).change(request));
            }
            DevicesAct::CancelUnpair => {
                self.unpairing.take_if(|unpairing| unpairing.call.is_none());
            }
            DevicesAct::ReplaceHeld(at) => {
                let held = self.held.as_ref()?.things.get(at as usize)?;
                if let Some(url) = held.url {
                    cx.effect(Effect::OpenUrl(url.to_owned()));
                }
            }
            DevicesAct::PutAwayHeld => self.held = None,
            DevicesAct::Remove(host) => {
                let name = unpaired_here(profile, &host.0, cx.told())?;
                let request = wire::UnpairRequest {
                    host_id: host.0.clone(),
                    others_too: false,
                };
                self.changing.push(Changing {
                    change: ListChange::Remove,
                    host: host.0,
                    name,
                    call: Call::Unpaired(cx.profile(profile).change(request)),
                });
            }
            DevicesAct::Add(target) => self.ssh.choose(&target),
            DevicesAct::TargetTyped(edit) => self.ssh.target_typed(edit),
            DevicesAct::AddTyped => self.ssh.choose_typed(),
            DevicesAct::ConnectsAsTyped(edit) => self.ssh.connects_as_typed(edit),
            DevicesAct::AddNameTyped(edit) => self.ssh.name_typed(edit),
            DevicesAct::AddChoice { choice, on } => self.ssh.tick(choice, on),
            DevicesAct::ConfirmAdd => {
                let account = signed_in_as(profile, cx.told());
                self.ssh.add(profile, account, cx);
            }
            DevicesAct::CancelAdd => self.ssh.cancel(),
            DevicesAct::ReplyTyped(edit) => self.ssh.typed(edit),
            DevicesAct::Reply => self.ssh.reply(cx),
            DevicesAct::StopAdding | DevicesAct::PutAwayAdding => self.ssh.stop(),
            DevicesAct::AddAgain => self.ssh.again(profile, cx),
            DevicesAct::PutAwayProblem => self.problem = None,
        }
        None
    }

    /// A device whose own ask waits here is answered rather than asked
    /// again.
    fn pair(&mut self, profile: &ProfileId, host: Vec<u8>, cx: &mut Cx<'_>) {
        let busy = matches!(&self.pairing, Some(Pairing::Asking(asking)) if asking.busy());
        if busy {
            return;
        }
        let told = cx.told();
        let ask = asked::waiting(profile, told)
            .find(|ask| ask.peer.as_ref().is_some_and(|peer| peer.host_id == host));
        let pairing = match ask {
            Some(ask) => {
                let peer = ask.peer.clone().unwrap_or_default();
                Pairing::Answering {
                    token: ask.token.clone(),
                    host,
                    platform: peer.platform(),
                    name: peer.name,
                    number: crate::pairing_digits(ask.number),
                }
            }
            None => {
                let fleet = told.fleet(profile).newest();
                let Some(entry) = fleet.and_then(|fleet| fleet.host(&host)) else {
                    return;
                };
                let (name, platform) = (entry.name().to_owned(), entry.platform());
                Pairing::Asking(Asking::new(profile, Of::HostId(host), name, platform, cx))
            }
        };
        self.put_away_pairing(cx);
        self.pairing = Some(pairing);
    }

    fn put_away_pairing(&mut self, cx: &mut Cx<'_>) {
        if let Some(Pairing::Asking(asking)) = self.pairing.take() {
            asking.put_away(cx);
        }
    }

    fn ignore(&mut self, profile: &ProfileId, host: Vec<u8>, ignored: bool, cx: &mut Cx<'_>) {
        let fleet = cx.told().fleet(profile).newest();
        let entry = fleet.and_then(|fleet| fleet.host(&host));
        let entry = entry.filter(|entry| entry.candidate().is_some());
        let Some(name) = entry
            .zip(fleet)
            .map(|(entry, fleet)| fleet.device_name(entry))
        else {
            return;
        };
        let request = wire::SetIgnoredRequest {
            host_id: host.clone(),
            ignored,
        };
        self.changing.push(Changing {
            host,
            change: match ignored {
                true => ListChange::Ignore,
                false => ListChange::Restore,
            },
            name,
            call: Call::Ignored(cx.profile(profile).change(request)),
        });
    }

    /// Whether a pairing sheet is open or under way.
    pub fn is_pairing(&self) -> bool {
        self.pairing.is_some()
    }

    /// What is half done on the list goes with it: a pairing on screen is
    /// withdrawn, a code stops working, and adding a machine stops after the
    /// step under way.
    pub fn settle(
        &mut self,
        profile: &ProfileId,
        shown: bool,
        seen: bool,
        cx: &mut Cx<'_>,
    ) -> Vec<News> {
        cx.follow(Follow::PairingAsks);
        let mut news = self.asked.settle(profile, cx);
        self.settle_changes(cx);
        self.updates.retain_mut(|it| !it.settle(cx));
        news.extend(self.ssh.settle(profile, shown, cx));
        if !shown {
            self.put_away_pairing(cx);
            self.code = None;
            self.unpairing.take_if(|unpairing| unpairing.call.is_none());
        }
        if !seen {
            self.marked.clear();
            self.ignored = false;
            self.told_seen.clear();
        }
        if let Some(Pairing::Asking(asking)) = &mut self.pairing {
            let paired = asking.settle(profile, cx);
            if let Some(News::Paired { host, .. }) = &paired {
                // It is new to nobody who paired it themselves.
                self.marked.remove(host);
            }
            news.extend(paired);
        }
        if let Some(code) = &mut self.code {
            news.extend(code.settle(profile, cx));
        }
        self.settle_unpairing(profile, cx);
        self.settle_paired(profile, cx);
        // A page goes with its device.
        if let crate::kit::Have::Have(fleet) = cx.told().fleet(profile) {
            self.open.take_if(|host| fleet.host(host).is_none());
        }
        if seen {
            self.settle_seen(profile, cx);
        }
        news
    }

    /// That a device was paired is no longer so once either side unpaired
    /// it. The list may hear of the pairing later than the one who paired.
    fn settle_paired(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let said = match &self.pairing {
            Some(Pairing::Asking(asking)) => asking.paired(),
            Some(Pairing::Answering { host, .. }) => Some(&**host),
            None => self.code.as_ref().and_then(Code::paired),
        };
        let Some(host) = said.map(<[u8]>::to_vec) else {
            self.stands = None;
            return;
        };
        if !matches!(cx.told().fleet(profile), crate::kit::Have::Have(_)) {
            return;
        }
        if unpair_asked(profile, &host, cx.told()) {
            self.stands = Some(host);
        } else if self.stands.take_if(|stood| *stood == host).is_some() {
            match self.pairing.is_some() {
                true => self.put_away_pairing(cx),
                false => self.code = None,
            }
        }
    }

    fn settle_changes(&mut self, cx: &mut Cx<'_>) {
        let mut i = 0;
        while i < self.changing.len() {
            let landed = match &mut self.changing[i].call {
                Call::Ignored(call) => cx.heard(call).map(|landed| landed.map(drop)),
                Call::Unpaired(call) => cx.heard(call).map(|landed| landed.map(drop)),
            };
            let Some(landed) = landed else {
                i += 1;
                continue;
            };
            let one = self.changing.remove(i);
            if let Err(failure) = landed {
                self.problem = Some((one.change, one.name, failure.into()));
            }
        }
    }

    /// The question goes with its device: once it is no longer paired,
    /// saying yes would act on nothing, or on another.
    fn settle_unpairing(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let Some(unpairing) = &mut self.unpairing else {
            return;
        };
        if let Some(landed) = cx.landed(&mut unpairing.call) {
            match landed {
                Ok(answer) => {
                    let fleet = cx.told().fleet_so_far(profile);
                    let host = fleet.and_then(|fleet| fleet.host(&unpairing.host));
                    let device = host.map(|host| host.name().to_owned());
                    let peer = || answer.peer.as_ref().map(|peer| peer.name.clone());
                    let things = answer.to_replace.iter();
                    let things: Vec<Held> = things
                        .filter_map(|it| held(it.what.as_ref()?, &unpairing.keys))
                        .collect();
                    if !things.is_empty() {
                        self.held = Some(HeldThere {
                            device: device.or_else(peer).unwrap_or_default(),
                            things,
                        });
                    }
                    self.unpairing = None;
                }
                Err(failure) => unpairing.failed = Some(failure.into()),
            }
            return;
        }
        if unpairing.call.is_none() && !unpair_asked(profile, &unpairing.host, cx.told()) {
            self.unpairing = None;
        }
    }

    /// The devices new on the list are looked at once the person is in
    /// front of it, and the daemon is told so for every client. Each stays
    /// marked here until the person leaves the list.
    fn settle_seen(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        cx.landed(&mut self.seeing);
        let fleet = cx.told().fleet(profile).newest();
        let fresh = fleet.into_iter().flat_map(|fleet| fleet.hosts());
        let fresh: BTreeSet<Vec<u8>> = fresh
            .filter(|host| host.fresh)
            .map(|host| host.host_id().to_vec())
            .collect();
        if !cx.facts().active || fresh.is_subset(&self.told_seen) || self.seeing.is_some() {
            return;
        }
        self.marked.extend(fresh.iter().cloned());
        self.told_seen.extend(fresh);
        let seen = wire::DevicesSeenRequest::default();
        self.seeing = Some(cx.profile(profile).change(seen));
    }

    /// Whether how a machine is to be added over SSH is being asked.
    pub fn choosing(&self) -> bool {
        self.ssh.choosing()
    }

    /// What adding a machine came to has been read.
    pub fn put_away_added(&mut self) {
        self.ssh.put_away_added();
    }

    pub fn view(&self, profile: &ProfileId, sandboxes: &Sandboxes, told: &Told) -> DevicesView {
        let ready = |act| view::offer(act, profile);
        let fleet = told.fleet(profile);
        let loading = !matches!(fleet, crate::kit::Have::Have(_));
        let fleet = fleet.newest();
        let here = fleet
            .and_then(|fleet| fleet.here())
            .map_or(&[][..], HostEntry::host_id);
        let devices = fleet.map_or_else(Vec::new, |fleet| {
            crate::devices(fleet, here, &HashSet::new())
        });
        let asking = match &self.pairing {
            Some(Pairing::Asking(asking)) if asking.busy() => asking.host(),
            _ => None,
        };
        let changing = |host: &[u8]| self.changing.iter().any(|one| one.host == host);
        let (ssh_typed, add_typed) = self.ssh.typed_view(profile);
        let rows = devices.iter().map(|device| {
            let entry = device.entry;
            let host = entry.host_id();
            let key = || ByteKey(host.to_vec());
            let trusted = entry.trusted();
            let busy = changing(host);
            let when = |shown: bool, act: DevicesAct| match (shown, busy) {
                (false, _) => Offer::Hidden,
                (true, true) => Offer::Disabled(Why::Working),
                (true, false) => ready(act),
            };
            let pairs =
                matches!(device.place, DevicePlace::Ready) || device.line == DeviceLine::Unpaired;
            let paired = (device.place == DevicePlace::Paired)
                .then_some(trusted)
                .flatten();
            // Every row is of the fleet read.
            let reach = fleet.map_or(Reach::Offline(crate::Offline::Plain), |fleet| {
                crate::reach(fleet, here, host)
            });
            let can = |may: bool, act: DevicesAct| match may {
                true => ready(act),
                false => Offer::Hidden,
            };
            DeviceRow {
                host: key(),
                name: device.name.clone(),
                platform: entry.platform(),
                place: device.place,
                line: device.line.clone(),
                // This device is here, not seen.
                last_seen_ms: trusted
                    .filter(|_| device.place != DevicePlace::ThisDevice)
                    .and_then(|trusted| trusted.last_seen_ms)
                    .filter(|at| *at > 0),
                introduced_by: (trusted.filter(|_| entry.fresh))
                    .map(|trusted| trusted.introduced_by.clone())
                    .filter(|name| !name.is_empty()),
                new: entry.fresh || self.marked.contains(host),
                version: entry.version().map(str::to_owned),
                signed_in: entry.account_signed_in(),
                paired_at_ms: paired
                    .map(|trusted| trusted.paired_at_ms)
                    .filter(|at| *at > 0),
                last_error: (!matches!(reach, Reach::Online(_))
                    && device.place == DevicePlace::Paired
                    && device.line != DeviceLine::Unpaired)
                    .then(|| entry.offline()?.last_dial_error.clone())
                    .flatten()
                    .filter(|error| !error.is_empty()),
                reach,
                addresses: entry
                    .candidate()
                    .map(|candidate| candidate.addrs.clone())
                    .unwrap_or_default(),
                tools: self.tools(profile, entry),
                sandboxes: sandboxes.on_its_page(profile, entry, told),
                open: ready(DevicesAct::Open(key())),
                files: can(runs_agents(entry), DevicesAct::Files(key())),
                new_agent: can(
                    fleet.is_some_and(|fleet| starts_there(fleet, host)),
                    DevicesAct::NewAgent(key()),
                ),
                get_pro: match reach {
                    Reach::Away => {
                        Offer::Ready(Act::Accounts(AccountsAct::GetPro(ByteKey(profile.clone()))))
                    }
                    _ => Offer::Hidden,
                },
                pair: match (pairs, asking) {
                    (false, _) => Offer::Hidden,
                    (true, Some(_)) => Offer::Disabled(Why::Working),
                    (true, None) => ready(DevicesAct::Pair(key())),
                },
                ignore: when(
                    device.place == DevicePlace::Ready,
                    DevicesAct::Ignore(key()),
                ),
                restore: when(
                    device.place == DevicePlace::Ignored,
                    DevicesAct::Restore(key()),
                ),
                unpair: when(
                    device.place == DevicePlace::Paired && device.line != DeviceLine::Unpaired,
                    DevicesAct::Unpair(key()),
                ),
                remove: when(
                    device.line == DeviceLine::Unpaired,
                    DevicesAct::Remove(key()),
                ),
            }
        });
        let ignored = devices.iter().any(|it| it.place == DevicePlace::Ignored);
        DevicesView {
            profile: ByteKey(profile.clone()),
            rows: rows.collect(),
            ignored_shown: self.ignored,
            show_ignored: match ignored {
                true => ready(DevicesAct::ShowIgnored(!self.ignored)),
                false => Offer::Hidden,
            },
            open: self.open.clone().map(ByteKey),
            add_device: match self.open {
                Some(_) => ready(DevicesAct::AddDevice),
                None => Offer::Hidden,
            },
            loading,
            pairing: self.pairing_view(profile, told),
            code: self.code.as_ref().map(|code| code.view(profile, told)),
            show_code: match self.code {
                Some(_) => Offer::Hidden,
                None => ready(DevicesAct::ShowCode),
            },
            ssh: self.ssh.offers(profile, &devices),
            ssh_looking: self.ssh.looking(),
            ssh_typed,
            add_typed,
            choosing: self.ssh.choices(profile, signed_in_as(profile, told)),
            adding: self.ssh.view(profile, told),
            unpair: self.unpair_view(profile, &devices, told),
            replace: self.held.as_ref().map(|held| ReplaceView {
                title: format!("Replace What {} Had", held.device),
                detail: format!(
                    "{} is unpaired, and gets nothing new. Whoever has it may still have these.",
                    held.device
                ),
                things: (held.things.iter().zip(0..))
                    .map(|(thing, at)| ReplaceRow {
                        name: thing.name.clone(),
                        detail: thing.detail.to_owned(),
                        open: match thing.url {
                            Some(_) => ready(DevicesAct::ReplaceHeld(at)),
                            None => Offer::Hidden,
                        },
                    })
                    .collect(),
                done: ready(DevicesAct::PutAwayHeld),
            }),
            problem: self
                .problem
                .as_ref()
                .map(|(change, name, why)| DevicesProblem {
                    change: *change,
                    name: name.clone(),
                    why: why.clone(),
                    put_away: ready(DevicesAct::PutAwayProblem),
                }),
        }
    }

    fn pairing_view(&self, profile: &ProfileId, told: &Told) -> Option<PairingView> {
        let put_away = view::offer(DevicesAct::PutAwayPairing, profile);
        let taken = |host: &[u8], name: &str| {
            let fleet = told.fleet(profile).newest();
            fleet.is_some_and(|fleet| crate::name_taken(fleet, host, name))
        };
        match self.pairing.as_ref()? {
            Pairing::Asking(asking) => {
                let ssh = self
                    .ssh
                    .reaches(asking.name())
                    .filter(|_| asking.unanswered());
                let add = ssh.map_or(Offer::Hidden, |target| {
                    view::offer(DevicesAct::Add(target.to_owned()), profile)
                });
                let name_taken = asking
                    .paired()
                    .is_some_and(|host| taken(host, asking.name()));
                Some(asking.view(profile, add, name_taken))
            }
            Pairing::Answering {
                token,
                host,
                name,
                platform,
                number,
            } => {
                let ask = asked::waiting(profile, told).find(|ask| ask.token == *token);
                let paired = told
                    .fleet(profile)
                    .newest()
                    .and_then(|fleet| fleet.host(host));
                let paired = paired.is_some_and(|entry| entry.trusted().is_some());
                let stage = match ask {
                    Some(ask) => PairingStage::Asked(self.asked.view(ask, None)),
                    None if self.asked.answering(token) => PairingStage::Waiting {
                        number: Some(number.clone()),
                    },
                    None => match asked::ended(&self.asked, name, paired) {
                        None => PairingStage::Paired,
                        Some(why) => PairingStage::Ended {
                            why,
                            try_again: Offer::Hidden,
                            get_pro: Offer::Hidden,
                            add_over_ssh: Offer::Hidden,
                        },
                    },
                };
                Some(PairingView {
                    name: name.clone(),
                    platform: *platform,
                    name_taken: stage == PairingStage::Paired && taken(host, name),
                    stage,
                    put_away,
                })
            }
        }
    }

    fn unpair_view(
        &self,
        profile: &ProfileId,
        devices: &[Device],
        told: &Told,
    ) -> Option<UnpairQuestion> {
        let unpairing = self.unpairing.as_ref()?;
        let device = devices
            .iter()
            .find(|device| device.entry.host_id() == unpairing.host)?;
        let ready = |act| view::offer(act, profile);
        let others = crate::unpair_others(devices, device.entry);
        let working = unpairing.call.is_some();
        let turn = |on: bool| match (others.is_empty() || unpairing.others_too == on, working) {
            (true, _) => Offer::Hidden,
            (false, true) => Offer::Disabled(Why::Working),
            (false, false) => ready(DevicesAct::UnpairOthers(on)),
        };
        Some(UnpairQuestion {
            host: ByteKey(unpairing.host.clone()),
            name: device.name.clone(),
            platform: device.entry.platform(),
            sandboxes: crate::sandboxes::stay_on(profile, &unpairing.host, told),
            secrets: crate::secrets::only_on(profile, &unpairing.host, told),
            turn_on: turn(true),
            turn_off: turn(false),
            others_too: unpairing.others_too && !others.is_empty(),
            others,
            failed: unpairing.failed.clone(),
            unpair: match working {
                true => Offer::Disabled(Why::Working),
                false => ready(DevicesAct::ConfirmUnpair),
            },
            cancel: match working {
                true => Offer::Disabled(Why::Working),
                false => ready(DevicesAct::CancelUnpair),
            },
        })
    }

    /// The asks waiting in this profile, and the yeses that did not pair.
    /// `other` names the profile when it is not the one in front.
    pub fn around(
        &self,
        profile: &ProfileId,
        other: Option<String>,
        told: &Told,
        around: &mut DevicesAround,
    ) {
        let asks = asked::waiting(profile, told);
        around
            .asks
            .extend(asks.map(|ask| self.asked.view(ask, other.clone())));
        around.failed.extend(self.asked.failed().iter().cloned());
    }

    /// The first device asking to pair with this profile, as the asks
    /// around show it.
    pub(crate) fn ask_here(&self, profile: &ProfileId, told: &Told) -> Option<AskView> {
        let ask = asked::waiting(profile, told).next()?;
        Some(self.asked.view(ask, None))
    }

    /// Whether the list has a device on it not looked at yet.
    pub fn new_on_list(&self, profile: &ProfileId, told: &Told) -> bool {
        let fleet = told.fleet(profile).newest();
        let mut hosts = fleet.into_iter().flat_map(|fleet| fleet.hosts());
        hosts.any(|host| host.fresh && !self.marked.contains(host.host_id()))
    }
}

/// A device on the list, as the fleet has it now.
fn listed<'a>(profile: &ProfileId, host: &[u8], told: &'a Told) -> Option<&'a HostEntry> {
    told.fleet(profile).newest()?.host(host)
}

/// The peer's name embedded in a version-2 QR pairing link (`https://<host>/p#<b64url>`),
/// so failures before reaching the peer (such as NeedsPro) still name the device.
fn link_peer_name(link: &str) -> Option<String> {
    let encoded = link.trim().split_once("/p#")?.1;
    let bytes = decode_base64url(encoded)?;
    // Version (1) + host_id (16) + secret (32) + port (2) + name_len (1) = 52.
    const HEAD_LEN: usize = 52;
    if bytes.len() < HEAD_LEN || bytes[0] != 2 {
        return None;
    }
    let name_len = usize::from(bytes[HEAD_LEN - 1]);
    let name = bytes.get(HEAD_LEN..HEAD_LEN + name_len)?;
    std::str::from_utf8(name)
        .ok()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for byte in input.bytes() {
        if byte == b'=' {
            break;
        }
        let val = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

/// A phone has no files to look through and runs no agents.
fn runs_agents(entry: &HostEntry) -> bool {
    !entry.platform().is_phone()
}

/// Whether New Agent is offered on another device: one in reach with a
/// coding tool on it. This one's is the page itself.
fn starts_there(fleet: &ui_state::FleetState, host: &[u8]) -> bool {
    let Some(entry) = fleet.host(host) else {
        return false;
    };
    let here = fleet.here().map_or(&[][..], HostEntry::host_id);
    let online = matches!(crate::reach(fleet, here, host), Reach::Online(_));
    !entry.here()
        && online
        && runs_agents(entry)
        && entry.providers.iter().any(|provider| provider.installed)
}

impl Devices {
    /// The coding tools a device has that said whether they are signed in,
    /// and `gh`, or that it is to be installed; with none of the tools there,
    /// the ones most people start with, to install.
    fn tools(&self, profile: &ProfileId, entry: &HostEntry) -> Vec<DeviceTool> {
        if !runs_agents(entry) {
            return Vec::new();
        }
        let to_install = |program: &str, name: String| DeviceTool {
            program: program.to_owned(),
            name,
            line: "Not installed".to_owned(),
            signed_in: false,
            buttons: vec![Button {
                label: "Install…".to_owned(),
                act: view::offer(DevicesAct::Install(program.to_owned()), profile),
            }],
            menu: Vec::new(),
        };
        let github = words::program(words::GITHUB);
        // One that has said nothing of it has an older amux, or is looking.
        let no_github = entry.github.as_ref().is_some_and(|it| !it.installed);
        let no_github = no_github.then(|| to_install(words::GITHUB, github.to_owned()));
        let named = entry.providers.iter();
        let named = named.filter(|provider| !provider.provider.is_empty());
        let mut installed = named
            .clone()
            .filter(|provider| provider.installed)
            .peekable();
        if installed.peek().is_none() {
            let had = named.filter(|provider| !provider.install_url.is_empty());
            let install =
                had.map(|it| to_install(&it.provider, long_name(&it.provider, it.name())));
            return install.chain(no_github).collect();
        }
        let tools = installed.filter_map(|it| {
            let account = it.accounts.iter().find(|account| account.current);
            let account = account.and_then(|account| account.account.as_ref());
            let account = account.map(|it| vec![it.email.as_str(), it.plan.as_str()]);
            Some(Tool {
                program: &it.provider,
                name: long_name(&it.provider, it.name()),
                signed_in: it.signed_in?,
                account: account.unwrap_or_default(),
                newest: &it.newest_version,
            })
        });
        let installed = entry.github.as_ref().filter(|it| it.installed);
        let github = installed.map(|it| Tool {
            program: words::GITHUB,
            name: github.to_owned(),
            signed_in: it.signed_in,
            account: vec![&it.account],
            newest: &it.newest_version,
        });
        let mut all: Vec<_> = tools.chain(github).collect();
        // Those that sign in with a press before those with a command to run.
        all.sort_by_key(|tool| sign_in_act(tool.program, entry).is_none());
        let all = all.into_iter();
        let all = all.map(|tool| self.tool(profile, entry, tool));
        all.chain(no_github).collect()
    }

    fn tool(&self, profile: &ProfileId, entry: &HostEntry, tool: Tool<'_>) -> DeviceTool {
        let program = tool.program.to_owned();
        let device = ByteKey(entry.host_id().to_vec());
        let there = |act: Offer| match entry.reachable() {
            true => act,
            false => Offer::Disabled(Why::OutOfReach),
        };
        let button = |label: &str, act| Button {
            label: label.to_owned(),
            act: there(act),
        };
        let mut updates = self.updates.iter();
        let updating = updates.find(|it| it.device == device.0 && it.program == program);
        let going = updating.is_some_and(|it| it.failed.is_none());
        let command = wire::agents::provider(&program).map(|known| known.sign_in_command);
        let sign_in = sign_in_act(&program, entry);
        let mut line = vec![match (tool.signed_in, &sign_in, command) {
            (true, ..) => "Signed in".to_owned(),
            (false, None, Some(command)) if !command.is_empty() => {
                let there = if entry.here() { "here" } else { "there" };
                format!("Not signed in. Run {there}: `{command}`")
            }
            (false, ..) => "Not signed in".to_owned(),
        }];
        if tool.signed_in {
            let account = tool.account.iter().filter(|it| !it.is_empty());
            line.extend(account.map(|it| (*it).to_owned()));
        }
        let mut buttons = Vec::new();
        let update = DevicesAct::Update {
            device: device.clone(),
            program: program.clone(),
        };
        match updating.map(|it| &it.failed) {
            Some(None) => line.push("Updating…".to_owned()),
            Some(Some(why)) => line.push(format!("It wasn’t updated: {why}")),
            None if !tool.newest.is_empty() => {
                let newest = tool.newest.strip_suffix(".0").unwrap_or(tool.newest);
                line.push(format!("{newest} is out"));
            }
            None => {}
        }
        if going || !tool.newest.is_empty() {
            buttons.push(button(
                "Update",
                match going {
                    true => Offer::Disabled(Why::Working),
                    false => view::offer(update, profile),
                },
            ));
        }
        let mut menu = Vec::new();
        let of = |act| Offer::Ready(Act::Sandboxes(ByteKey(profile.clone()), act));
        match (tool.signed_in, sign_in) {
            (true, Some(act)) => menu.push(button("Sign In Again", of(act))),
            (false, Some(act)) => buttons.push(button("Sign In", of(act))),
            (false, None) if command.is_some_and(|it| !it.is_empty()) => {
                buttons.push(Button {
                    label: "Copy".to_owned(),
                    act: view::offer(DevicesAct::CopyCommand(program.clone()), profile),
                });
            }
            _ => {}
        }
        DeviceTool {
            program,
            name: tool.name,
            line: line.join(" · "),
            signed_in: tool.signed_in,
            buttons,
            menu,
        }
    }
}

/// A program on a device, as its entry has it.
struct Tool<'a> {
    program: &'a str,
    name: String,
    signed_in: bool,
    /// Whose sign-in it is, the parts of it that are known.
    account: Vec<&'a str>,
    newest: &'a str,
}

/// The program is Claude Code; the agent it runs is Claude.
fn long_name(program: &str, name: &str) -> String {
    match program == wire::agents::claude().id {
        true => "Claude Code".to_owned(),
        false => name.to_owned(),
    }
}

/// Why a pairing came to nothing, from how its call failed.
fn end_of(failure: Failure) -> PairEnd {
    match failure {
        Failure::Refused(error) => match error.detail::<wire::PairingError>() {
            Some(why) => PairEnd::of(&why),
            None => PairEnd::Failed {
                words: error.message,
            },
        },
        Failure::NotSent(_) => PairEnd::Unreachable,
        Failure::Unsure(words) => PairEnd::Failed { words },
    }
}

fn provider_kinds(profile: &ProfileId, told: &Told) -> Vec<(Vec<u8>, ProviderKind)> {
    let known = Known::of(profile, told).into_iter();
    let providers = known.flat_map(|known| &known.said.providers);
    let kinds = providers.filter_map(|at| {
        let kind = ProviderKind::of(at.kind())?;
        Some((at.sandbox_provider_id.clone(), kind))
    });
    kinds.collect()
}

/// Something a lost device held that is no secret.
fn held(what: &What, keys: &[(Vec<u8>, ProviderKind)]) -> Option<Held> {
    match what {
        What::SignIn(program) => Some(words::held_program(program)),
        What::SandboxProviderId(at) => {
            let (_, kind) = keys.iter().find(|(id, _)| id == at)?;
            // A computer has no key: it is a device of its own.
            (*kind != ProviderKind::Device).then(|| words::held_key(*kind))
        }
        What::File(file) => Some(words::held_file(&file.repository, &file.path)),
        What::SecretId(_) => None,
    }
}

/// Whether unpairing this device is asked about: it is paired, and still
/// trusts this one.
fn unpair_asked(profile: &ProfileId, host: &[u8], told: &Told) -> bool {
    let fleet = told.fleet(profile).newest();
    let Some(fleet) = fleet else {
        return false;
    };
    let here = fleet.here().map_or(&[][..], HostEntry::host_id);
    let device = crate::devices(fleet, here, &HashSet::new())
        .into_iter()
        .find(|device| device.entry.host_id() == host);
    device.is_some_and(|device| {
        device.place == DevicePlace::Paired && device.line != DeviceLine::Unpaired
    })
}

/// The name of a paired device that no longer trusts this one.
fn unpaired_here(profile: &ProfileId, host: &[u8], told: &Told) -> Option<String> {
    let fleet = told.fleet(profile).newest()?;
    let here = fleet.here().map_or(&[][..], HostEntry::host_id);
    let devices = crate::devices(fleet, here, &HashSet::new());
    let device = devices
        .into_iter()
        .find(|device| device.entry.host_id() == host)?;
    (device.line == DeviceLine::Unpaired).then_some(device.name)
}

fn unpair_others(profile: &ProfileId, host: &[u8], told: &Told) -> Vec<String> {
    let Some(fleet) = told.fleet(profile).newest() else {
        return Vec::new();
    };
    let here = fleet.here().map_or(&[][..], HostEntry::host_id);
    let devices = crate::devices(fleet, here, &HashSet::new());
    let device = devices.iter().find(|device| device.entry.host_id() == host);
    device.map_or_else(Vec::new, |device| {
        crate::unpair_others(&devices, device.entry)
    })
}

/// The account a machine added from this profile is signed in to.
fn signed_in_as(profile: &ProfileId, told: &Told) -> Option<String> {
    let profile = crate::accounts::profile(profile, told)?;
    let signed_in = crate::accounts::Standing::of(profile).signed_in();
    (signed_in && !profile.email.is_empty()).then(|| profile.email.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_lost_device_held_is_named_as_the_person_knows_it() {
        let boat = vec![0xb0; 16];
        let atlas = vec![0x5e; 16];
        let keys = [(boat, ProviderKind::Boat), (atlas, ProviderKind::Device)];
        let named = |what: What| held(&what, &keys).map(|held| (held.name, held.url.is_some()));
        let some = |name: &str, page| Some((name.to_owned(), page));
        let sign_in = |program: &str| named(What::SignIn(program.to_owned()));
        assert_eq!(sign_in("claude"), some("Claude sign-in", true));
        assert_eq!(sign_in("github"), some("GitHub sign-in", true));
        let key = |byte| named(What::SandboxProviderId(vec![byte; 16]));
        assert_eq!(key(0xb0), some("boat key", true));
        // A computer has none: it is a device, and unpaired like one.
        assert_eq!(key(0x5e), None);
        let file = What::File(wire::RepositoryFile {
            repository: "github.com/acme/shop".to_owned(),
            path: "web/.env".to_owned(),
        });
        assert_eq!(named(file), some("web/.env of shop", false));
    }
}
