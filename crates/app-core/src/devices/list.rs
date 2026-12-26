//! The device list every client draws: the devices this machine is paired
//! with, the ones it could pair with, and the ones its person ignores, each
//! with what its row says. Clients word it; none decides any of it.

use std::collections::HashSet;

use serde::Serialize;
use ui_state::FleetState;
use wire::{HostEntry, RouteKind};

use crate::fleet::projection::{Offline, Reach, reach};

/// Where a device list puts a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, uniffi::Enum)]
pub enum DevicePlace {
    /// This machine itself.
    ThisDevice,
    Paired,
    /// Running amux, not paired, and reachable to ask.
    Ready,
    /// Not paired, and the person said not to offer it, whether or not it
    /// is around.
    Ignored,
}

/// What a device's row says of how it stands with this machine.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
pub enum DeviceLine {
    ThisDevice,
    /// Connected with nothing in between, on a network both are on.
    Local,
    /// Connected with nothing in between, across networks.
    Direct,
    /// Connected through `ssh`.
    Ssh,
    /// Connected through amux's relay.
    Relayed,
    /// Connected over a route this build cannot name.
    Online,
    /// Out of reach only because this device is still dialling it: a phone
    /// drops every link while it is put away and dials them all again when
    /// it comes back.
    Connecting,
    /// Paired, and seen only by the relay, which the account's free plan
    /// does not carry to.
    Away,
    /// Paired, and the two have never had a connection: the other one has
    /// not been told yet, or has been off since.
    NotYet,
    /// Out of reach because this machine is signed out of its account.
    SignedOut,
    /// It no longer trusts this machine.
    Unpaired,
    Offline,
    /// Not paired, on this machine's account.
    OnAccount,
    /// Not paired, found on this network.
    Nearby,
    /// Not paired, and a paired device announces it.
    Through {
        name: String,
    },
    /// Not paired, and only the relay reaches it, which the account's free
    /// plan does not carry to.
    NeedsPro,
    /// Ignored, and not around now.
    NotAround,
}

impl DeviceLine {
    /// Where a row with this line sorts within its group: the nearest route
    /// first. One still being dialled lists among the relayed devices, by
    /// name, since the relay reaches it wherever it is, so the list does
    /// not reorder the moment it answers that way.
    fn rank(&self) -> u8 {
        match self {
            DeviceLine::ThisDevice => 0,
            DeviceLine::Local => 1,
            DeviceLine::Direct => 2,
            DeviceLine::Ssh => 3,
            DeviceLine::Relayed | DeviceLine::Connecting => 4,
            DeviceLine::Online => 5,
            DeviceLine::Away => 6,
            DeviceLine::NotYet
            | DeviceLine::SignedOut
            | DeviceLine::Unpaired
            | DeviceLine::Offline => 7,
            DeviceLine::OnAccount => 8,
            DeviceLine::Nearby => 9,
            DeviceLine::Through { .. } => 10,
            DeviceLine::NeedsPro => 11,
            DeviceLine::NotAround => 12,
        }
    }
}

/// One row of the device list.
#[derive(Clone, Debug, PartialEq)]
pub struct Device<'a> {
    pub entry: &'a HostEntry,
    /// What it is called, told apart from any other of its name.
    pub name: String,
    pub place: DevicePlace,
    pub line: DeviceLine,
}

/// Every device this machine knows, in the order every device list draws
/// them: this machine, the paired ones, the ones ready to pair, then the
/// ignored; within each the nearest first, then by name without regard to
/// case.
///
/// `dialling` is the hosts this device is still dialling and has not yet
/// heard fail: only the client knows that, since it depends on when the app
/// last came to the foreground. A paired host in it that is otherwise out of
/// reach for no known reason, with no failed dial on record, reads
/// [`DeviceLine::Connecting`]. A client that keeps its links whatever it
/// shows passes an empty set.
pub fn devices<'a>(
    fleet: &'a FleetState,
    local_host: &[u8],
    dialling: &HashSet<Vec<u8>>,
) -> Vec<Device<'a>> {
    let mut devices: Vec<Device> = fleet
        .hosts()
        .filter(|entry| !entry.is_sandbox())
        .map(|entry| device(fleet, local_host, dialling, entry))
        .collect();
    devices.sort_by_cached_key(|device| {
        (
            device.place,
            device.line.rank(),
            device.name.to_lowercase(),
            device.entry.host_id().to_vec(),
        )
    });
    devices
}

/// The other paired devices that can be told to forget `host` as it is
/// unpaired here, by name: a phone is never paired with another phone.
pub fn unpair_others(devices: &[Device], host: &HostEntry) -> Vec<String> {
    let mut names: Vec<String> = devices
        .iter()
        .filter(|device| device.place == DevicePlace::Paired)
        .filter(|other| {
            other.entry.host_id() != host.host_id()
                && !(host.platform().is_phone() && other.entry.platform().is_phone())
        })
        .map(|other| other.name.clone())
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Whether this device or another paired one has `name`, which is that of
/// `host`, just paired: renaming one would tell them apart.
pub fn name_taken(fleet: &FleetState, host: &[u8], name: &str) -> bool {
    let mut others = fleet
        .hosts()
        .filter(|other| other.trusted().is_some() && !other.is_sandbox())
        .filter(|other| other.host_id() != host);
    others.any(|other| wire::same_device_name(other.name(), name))
}

/// One device as the list draws it.
fn device<'a>(
    fleet: &FleetState,
    local_host: &[u8],
    dialling: &HashSet<Vec<u8>>,
    entry: &'a HostEntry,
) -> Device<'a> {
    let (place, line) = if entry.host_id() == local_host {
        (DevicePlace::ThisDevice, DeviceLine::ThisDevice)
    } else if let Some(candidate) = entry.candidate() {
        let place = if candidate.ignored {
            DevicePlace::Ignored
        } else {
            DevicePlace::Ready
        };
        (place, candidate_line(fleet, candidate))
    } else {
        (
            DevicePlace::Paired,
            paired_line(fleet, local_host, dialling, entry),
        )
    };
    Device {
        entry,
        name: fleet.device_name(entry),
        place,
        line,
    }
}

/// On the account comes before nearby: it tells the person's own machine
/// from a stranger's of the same name on the same network.
fn candidate_line(fleet: &FleetState, candidate: &wire::Candidate) -> DeviceLine {
    if candidate.needs_pro {
        DeviceLine::NeedsPro
    } else if candidate
        .announced_by
        .iter()
        .any(wire::Host::is_cloud_relay)
    {
        DeviceLine::OnAccount
    } else if candidate.nearby() {
        DeviceLine::Nearby
    } else if let Some(through) = candidate.through_paired().next() {
        DeviceLine::Through {
            name: match fleet.host(&through.host_id) {
                Some(host) => fleet.device_name(host),
                None => through.name.clone(),
            },
        }
    } else {
        DeviceLine::NotAround
    }
}

fn paired_line(
    fleet: &FleetState,
    local_host: &[u8],
    dialling: &HashSet<Vec<u8>>,
    entry: &HostEntry,
) -> DeviceLine {
    let undecided = entry
        .offline()
        .is_none_or(|offline| offline.last_dial_error.is_none());
    match reach(fleet, local_host, entry.host_id()) {
        Reach::Online(RouteKind::Local) => DeviceLine::Local,
        Reach::Online(RouteKind::Direct) => DeviceLine::Direct,
        Reach::Online(RouteKind::Ssh) => DeviceLine::Ssh,
        Reach::Online(RouteKind::Relay) => DeviceLine::Relayed,
        Reach::Online(RouteKind::Unspecified) => DeviceLine::Online,
        Reach::Away => DeviceLine::Away,
        Reach::Offline(Offline::Revoked) => DeviceLine::Unpaired,
        Reach::Offline(Offline::Plain) if undecided && dialling.contains(entry.host_id()) => {
            DeviceLine::Connecting
        }
        Reach::Offline(_)
            if entry
                .trusted()
                .is_some_and(|trusted| trusted.last_seen_ms.is_none()) =>
        {
            DeviceLine::NotYet
        }
        Reach::Offline(Offline::SignedOut) => DeviceLine::SignedOut,
        Reach::Offline(Offline::Plain) => DeviceLine::Offline,
    }
}

/// Why a device only the relay reaches is away on the free plan, as the
/// terminal client and the command line say it.
pub const FREE_PLAN_AWAY: &str = "relayed connections need Pro";

/// What a row says of how its device stands with this one, as the terminal
/// client and the command line say it. The apps word [`DeviceLine`] in
/// their own languages.
pub fn device_words(device: &Device) -> String {
    let words = match &device.line {
        DeviceLine::ThisDevice => "this device".to_owned(),
        DeviceLine::Local => "local".to_owned(),
        DeviceLine::Direct => "direct".to_owned(),
        DeviceLine::Ssh => "ssh".to_owned(),
        DeviceLine::Relayed => "relayed".to_owned(),
        DeviceLine::Online => "online".to_owned(),
        DeviceLine::Connecting => "connecting".to_owned(),
        DeviceLine::Away => format!("away · {FREE_PLAN_AWAY}"),
        DeviceLine::NotYet => "hasn’t connected yet".to_owned(),
        DeviceLine::SignedOut => "offline · this device is signed out".to_owned(),
        DeviceLine::Unpaired => "unpaired this device".to_owned(),
        DeviceLine::Offline => match last_seen(device.entry) {
            Some(seen) => format!("offline · seen {seen}"),
            None => "offline".to_owned(),
        },
        DeviceLine::OnAccount => "on your account".to_owned(),
        DeviceLine::Nearby => "nearby".to_owned(),
        DeviceLine::Through { name } => format!("through {name}"),
        DeviceLine::NeedsPro => "needs Pro".to_owned(),
        DeviceLine::NotAround => "not around".to_owned(),
    };
    let introduced = device
        .entry
        .trusted()
        .filter(|_| device.entry.fresh)
        .map(|trusted| trusted.introduced_by.as_str())
        .filter(|name| !name.is_empty());
    match introduced {
        Some(name) => format!("added by {name} · {words}"),
        None => words,
    }
}

/// The day the device was last connected, where somebody kept it.
fn last_seen(entry: &HostEntry) -> Option<String> {
    let at = entry.trusted()?.last_seen_ms.filter(|at| *at > 0)?;
    day_words(at, &jiff::Zoned::now())
}

/// The day `at_ms` fell on as a device list says it: "today", "yesterday",
/// else the date, with its year when that is not this one.
pub fn day_words(at_ms: i64, now: &jiff::Zoned) -> Option<String> {
    let at = jiff::Timestamp::from_millisecond(at_ms)
        .ok()?
        .to_zoned(now.time_zone().clone())
        .date();
    let today = now.date();
    Some(if at >= today {
        "today".to_owned()
    } else if at.tomorrow().ok()? == today {
        "yesterday".to_owned()
    } else if at.year() == today.year() {
        at.strftime("%-d %b").to_string()
    } else {
        at.strftime("%-d %b %Y").to_string()
    })
}
