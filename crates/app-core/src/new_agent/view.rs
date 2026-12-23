use wire::{AgentNameProblem, ByteKey};

use super::folders::{FoldersView, in_repository};
use super::offers::Offered;
use super::rules::{devices, plan_after, platform};
use super::{Device, FoldersAct, Manner, NewAgent, NewAgentAct, WhyNot};
use crate::kit::{Given, ProfileId, Shared, Told};
use crate::message::{Chip, NotAttached};
use crate::{Act, FieldId, NewAgentPick, Offer, Reach, SettingChange, Why};

/// The page an agent is started from.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NewAgentView {
    /// The profile it is for, by its id.
    pub profile: ByteKey,
    pub field: Given,
    pub chips: Vec<Chip>,
    /// Nothing is in the field: what a client shows in place of its prompt
    /// to write.
    pub blank: bool,
    pub name: Given,
    pub name_problem: Option<AgentNameProblem>,
    pub devices: Vec<DeviceChoice>,
    /// The device it was to run on is no longer paired.
    pub device_gone: bool,
    pub folder: Option<ChosenFolder>,
    /// Opens the chooser; on every device's folders where an app shows them
    /// side by side.
    pub choose_folder: Offer,
    pub choose_folder_anywhere: Offer,
    pub folders: Option<FoldersView>,
    /// Why a folder was not kept, or not taken off its device's list.
    pub folder_not_changed: Option<WhyNot>,
    pub agents: Vec<AgentChoice>,
    /// The list of agents and their settings is open to pick from.
    pub picking: bool,
    /// Opens it, or closes it.
    pub turn_picker: Offer,
    /// The agent the person had picked, which its device no longer offers.
    pub gave_way: Option<String>,
    /// Whether it gets a workspace of its own; absent where it can have
    /// none.
    pub new_workspace: Option<bool>,
    /// Steps through the permissions that still ask, and planning: the
    /// terminal's Shift+Tab. Tab is never it: it goes on to what is next.
    pub step: Offer,
    pub start: Offer,
    /// What Return does: starts it, or asks for a folder where that is all
    /// there is to say.
    pub enter: Offer,
    pub unattached: Option<NotAttached>,
    /// Why this is back.
    pub why: Option<WhyNot>,
    pub put_away: Offer,
    /// How many other starts came back, and wait for this page to be free.
    pub waiting: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DeviceChoice {
    pub device: ByteKey,
    pub name: String,
    pub here: bool,
    pub platform: wire::Platform,
    pub reach: Reach,
    pub chosen: bool,
    pub pick: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChosenFolder {
    pub path: String,
    /// What a client calls it.
    pub name: String,
    pub mark: Option<crate::Repository>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentChoice {
    /// Its provider's id.
    pub agent: String,
    pub name: String,
    pub chosen: bool,
    /// Signed out on that device, with the provider's own words for what to
    /// do about it.
    pub signed_out: Option<String>,
    pub offered: Offered,
    /// What it starts with; for one that is not chosen, what it would.
    pub settings: Option<Shared<crate::SettingsView>>,
    pub pick: Offer,
}

impl NewAgentView {
    pub fn fields(&self) -> Vec<(FieldId, Given)> {
        let profile = &self.profile;
        let mut fields = vec![
            (FieldId::NewAgent(profile.clone()), self.field.clone()),
            (FieldId::NewAgentName(profile.clone()), self.name.clone()),
        ];
        if let Some(folders) = &self.folders {
            let id = FieldId::NewAgentFolder(profile.clone());
            fields.push((id, folders.words.clone()));
        }
        fields
    }
}

pub(super) fn act(profile: &ProfileId, act: NewAgentAct) -> Act {
    Act::NewAgent(ByteKey(profile.clone()), act)
}

impl NewAgent {
    pub fn view(&self, profile: &ProfileId, manner: &Manner, told: &Told) -> NewAgentView {
        let of = |does: NewAgentAct| Offer::Ready(act(profile, does));
        let page = &self.page;
        let host = self.host(profile, told);
        let folder = page.folder.as_ref();
        let start = match (self.may_start(profile, manner, told), self.target()) {
            (Ok(()), Some(target)) => of(NewAgentAct::Start(target)),
            (Err(why), _) => Offer::Disabled(why),
            (Ok(()), None) => Offer::Hidden,
        };
        let open = |on: Option<&Vec<u8>>| {
            let on = on.map(|on| ByteKey(on.clone()));
            of(NewAgentAct::Folders(FoldersAct::Open(on)))
        };
        let choose_folder = match page.device.id() {
            Some(device) => open(Some(device)),
            None => Offer::Disabled(Why::NoDevice),
        };
        let agents = self.agent_choices(profile, told);
        let turn_picker = match agents.is_empty() {
            true => Offer::Hidden,
            false => of(NewAgentAct::Picking(!page.picking)),
        };
        let says = page.unattached.is_some()
            || page.why.is_some()
            || page.gave_way.is_some()
            || self.not_changed.is_some();
        NewAgentView {
            profile: ByteKey(profile.clone()),
            field: page.message.field().given(),
            chips: page.message.chips(),
            blank: page.message.words().is_empty(),
            name: page.name.given(),
            name_problem: page.called().err(),
            devices: self.device_choices(profile, told),
            device_gone: page.device == Device::Gone,
            folder: folder.map(|folder| {
                let listed = host.and_then(|host| {
                    let mut folders = host.folders.iter();
                    folders.find(|at| at.path == folder.path)
                });
                let path = folder.path.as_str();
                let last = path.rsplit(['/', '\\']).find(|part| !part.is_empty());
                let checkout = listed.and_then(|at| at.checkout.as_ref());
                ChosenFolder {
                    path: path.to_owned(),
                    name: listed
                        .map_or(last.unwrap_or(path), |at| &at.name)
                        .to_owned(),
                    mark: checkout.and_then(|at| crate::Repository::of_checkout(Some(at), path)),
                }
            }),
            enter: match &start {
                Offer::Disabled(Why::NoFolder) => choose_folder.clone(),
                start => start.clone(),
            },
            choose_folder_anywhere: match devices(profile, told).is_empty() {
                true => Offer::Disabled(Why::NoDevice),
                false => open(None),
            },
            choose_folder,
            folders: self.folders_view(profile, told),
            folder_not_changed: self.not_changed.clone(),
            agents,
            picking: page.picking,
            turn_picker,
            gave_way: page.gave_way.clone(),
            new_workspace: folder
                .filter(|folder| in_repository(folder, host) != Some(false))
                .map(|_| page.new_workspace),
            step: self.step().map_or(Offer::Hidden, of),
            start,
            unattached: page.unattached.clone(),
            why: page.why.clone(),
            put_away: match says {
                true => of(NewAgentAct::PutAwayNotices),
                false => Offer::Hidden,
            },
            waiting: self.returned.len() as u32,
        }
    }

    /// The agents there are to pick from, while the list of them is open.
    pub fn picking(&self, profile: &ProfileId, told: &Told) -> Option<Vec<AgentChoice>> {
        self.page.picking.then(|| self.agent_choices(profile, told))
    }

    fn device_choices(&self, profile: &ProfileId, told: &Told) -> Vec<DeviceChoice> {
        let Some(fleet) = told.fleet_so_far(profile) else {
            return Vec::new();
        };
        let here = fleet.here().map_or(&[][..], |host| host.host_id());
        let devices = devices(profile, told).into_iter();
        devices
            .map(|host| {
                let device = ByteKey(host.host_id().to_vec());
                DeviceChoice {
                    name: fleet.device_name(host),
                    here: host.here(),
                    platform: platform(host),
                    reach: crate::reach(fleet, here, host.host_id()),
                    chosen: self.page.device.id() == Some(&device.0),
                    pick: match host.reachable() {
                        true => Offer::Ready(act(profile, NewAgentAct::OnDevice(device.clone()))),
                        false => Offer::Disabled(Why::OutOfReach),
                    },
                    device,
                }
            })
            .collect()
    }

    fn agent_choices(&self, profile: &ProfileId, told: &Told) -> Vec<AgentChoice> {
        let Some(host) = self.host(profile, told) else {
            return Vec::new();
        };
        let chosen = self.page.agent.as_ref().map(|agent| agent.id.as_str());
        let providers = host.providers.iter();
        providers
            .map(|provider| {
                let id = provider.provider.as_str();
                let chosen = chosen == Some(id);
                let descriptor = provider.descriptor.as_ref();
                let hint = descriptor.map(|at| at.sign_in_hint.clone());
                let choices = chosen.then_some(&self.page.chosen);
                AgentChoice {
                    agent: id.to_owned(),
                    name: provider.name().to_owned(),
                    chosen,
                    signed_out: (provider.signed_in == Some(false))
                        .then(|| hint.unwrap_or_default()),
                    offered: self.offers.state(host.host_id(), id),
                    settings: self.offers.settings(host.host_id(), id, choices),
                    pick: Offer::Ready(act(profile, NewAgentAct::Agent(id.to_owned()))),
                }
            })
            .collect()
    }

    /// What an agent started now would run on, once its device has said.
    pub(super) fn settings(&self) -> Option<Shared<crate::SettingsView>> {
        let device = self.page.device.id()?;
        let agent = self.page.agent.as_ref()?.id.as_str();
        self.offers.settings(device, agent, Some(&self.page.chosen))
    }

    /// The next of the settings one key steps through, as in a chat.
    fn step(&self) -> Option<NewAgentAct> {
        let device = self.page.device.id()?;
        let agent = self.page.agent.as_ref()?.id.as_str();
        let settings = self.settings()?;
        let plan_after = plan_after(self.offers.catalogue(device, agent)?);
        let pick = match crate::cycle_step(&settings, plan_after)? {
            SettingChange::Mode(mode) => NewAgentPick::Mode(Some(mode)),
            SettingChange::Permission(permission) => NewAgentPick::Permission(Some(permission)),
            SettingChange::Model(_) | SettingChange::Effort(_) => return None,
        };
        let agent = agent.to_owned();
        Some(NewAgentAct::Pick { agent, pick })
    }
}
