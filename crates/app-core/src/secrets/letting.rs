//! Letting another device of the person's open their secrets.
//!
//! Pairing a device gives it none, so the person is asked, on a device that
//! opens them, while amux is open on both. They are asked by themselves once
//! for each device; from the page they can be asked at any time.

use std::collections::BTreeSet;

use wire::SecretDevice;

use super::once::opened_by;
use super::{Said, said, words};
use crate::kit::{Cx, Effect, LetInWent, ProfileId, Told};

/// How long a device's id is.
const ID: usize = 16;

#[derive(Debug, Default)]
pub(super) struct Letting {
    not_now: NotNow,
    /// The devices on their way in.
    going: BTreeSet<Vec<u8>>,
    /// This app says it guards vaults.
    guarding: bool,
    /// The person was looking at it then.
    looking: bool,
}

/// The devices the person was asked about and did not let in.
#[derive(Debug, Default)]
enum NotNow {
    #[default]
    Unasked,
    Asked,
    Read(BTreeSet<Vec<u8>>),
}

/// How far a device is from opening what this one does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Standing {
    /// It opens all that this one does.
    In,
    /// It could be let in, but amux isn't open there.
    Away,
    CanBeLetIn,
}

/// What is kept between runs, by the profile.
fn kept(profile: &ProfileId) -> String {
    let id = profile.iter().map(|byte| format!("{byte:02x}"));
    format!("secrets-not-now/{}", id.collect::<String>())
}

pub(super) fn own<'a>(profile: &ProfileId, told: &'a Told) -> Option<&'a [u8]> {
    Some(told.fleet_so_far(profile)?.here()?.host_id())
}

/// The other devices of the person's that open secrets or could, and how
/// each stands. None are let in from a device that opens none itself.
pub(super) fn others<'a>(profile: &ProfileId, told: &'a Told) -> Vec<(&'a SecretDevice, Standing)> {
    let (Some(said), Some(own)) = (said(profile, told), own(profile, told)) else {
        return Vec::new();
    };
    let mut devices = said.devices.iter();
    let here = devices.find(|it| it.host_id == own);
    let here = here.map_or(&[][..], |it| &it.opens_vaults);
    let others = said.devices.iter().filter(|it| it.host_id != own);
    let standing = |it: &SecretDevice| {
        let lacks = here.iter().any(|vault| !it.opens_vaults.contains(vault));
        match (lacks, it.can_be_let_in) {
            (false, _) => Standing::In,
            (true, true) => Standing::CanBeLetIn,
            (true, false) => Standing::Away,
        }
    };
    others.map(|it| (it, standing(it))).collect()
}

/// The button to allow what this device then asks its person who they are for.
pub(crate) fn allow(profile: &ProfileId, told: &Told) -> String {
    let own = own(profile, told);
    let mut devices = said(profile, told).into_iter().flat_map(|it| &it.devices);
    words::allow(devices.find(|it| Some(&it.host_id[..]) == own))
}

/// Whether this device opens the secret of this id.
pub(crate) fn opens_here(profile: &ProfileId, id: &[u8], told: &Told) -> bool {
    let (Some(said), Some(own)) = (said(profile, told), own(profile, told)) else {
        return false;
    };
    let mut secrets = said.secrets.iter();
    let one = secrets.find(|one| one.id == id);
    one.is_some_and(|one| opened_by(said, one).any(|it| it.host_id == own))
}

impl Letting {
    /// The device to ask about unprompted: there is something for it to
    /// open, and the person was not asked about it before.
    pub(super) fn asks<'a>(&self, profile: &ProfileId, told: &'a Told) -> Option<&'a SecretDevice> {
        let NotNow::Read(not_now) = &self.not_now else {
            return None;
        };
        if said(profile, told).is_none_or(|said: &Said| said.secrets.is_empty()) {
            return None;
        }
        let mut others = others(profile, told).into_iter();
        let asked = |it: &SecretDevice| not_now.contains(&it.host_id);
        let found = others.find(|(it, at)| *at == Standing::CanBeLetIn && !asked(it));
        found.map(|(it, _)| it)
    }

    pub(super) fn going(&self, host: &[u8]) -> bool {
        self.going.contains(host)
    }

    pub(super) fn let_in(&mut self, profile: &ProfileId, to: &[u8], cx: &mut Cx<'_>) {
        let told = cx.told();
        let others = others(profile, told);
        let device = others.into_iter().find(|(it, _)| it.host_id == to);
        let (Some(own), Some((device, Standing::CanBeLetIn))) = (own(profile, told), device) else {
            return;
        };
        if self.going(to) {
            return;
        }
        let let_in = Effect::LetIn {
            profile: profile.clone(),
            own: own.to_vec(),
            to: to.to_vec(),
            why: words::lets_in(&device.name),
        };
        self.going.insert(to.to_vec());
        cx.effect(let_in);
    }

    pub(super) fn not_now(&mut self, profile: &ProfileId, host: Vec<u8>, cx: &mut Cx<'_>) {
        if let NotNow::Read(not_now) = &mut self.not_now
            && not_now.insert(host)
        {
            let bytes = not_now.iter().flatten().copied().collect();
            cx.effect(Effect::Keep {
                name: kept(profile),
                bytes: Some(bytes),
            });
        }
    }

    /// Answers the device that was not let in and why, where that is
    /// something the person did not choose.
    pub(super) fn settle(
        &mut self,
        profile: &ProfileId,
        cx: &mut Cx<'_>,
    ) -> Option<(String, String)> {
        let told = cx.told();
        let own = said(profile, told).and_then(|_| own(profile, told));
        let own = own.map(<[u8]>::to_vec);
        let looking = cx.facts().active;
        let came_back = looking && !std::mem::replace(&mut self.looking, looking);
        if let Some(own) = own {
            let profile = profile.clone();
            if !std::mem::replace(&mut self.guarding, true) {
                cx.effect(Effect::GuardSecrets { profile, own });
            } else if came_back {
                cx.effect(Effect::SayWhatOpens { profile });
            }
        }
        if matches!(self.not_now, NotNow::Unasked) {
            let name = kept(profile);
            cx.effect(Effect::ReadKept { name });
            self.not_now = NotNow::Asked;
        }
        if let Some(bytes) = cx.kept(&kept(profile)) {
            let bytes = bytes.unwrap_or_default();
            let (hosts, _) = bytes.as_chunks::<ID>();
            let hosts = hosts.iter().map(|host| host.to_vec());
            self.not_now = NotNow::Read(hosts.collect());
        }
        let mut trouble = None;
        for (to, went) in cx.let_in(profile) {
            self.going.remove(&to);
            if let LetInWent::Failed(why) = went {
                let said = said(profile, cx.told());
                let mut devices = said.into_iter().flat_map(|said| &said.devices);
                let device = devices.find(|it| it.host_id == to);
                let name = device.map_or("", |it| &it.name);
                trouble = Some((words::not_let_in(name), why));
            }
        }
        trouble
    }
}
