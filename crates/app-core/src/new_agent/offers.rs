//! What each agent can be started with, as its device says.

use std::collections::BTreeMap;

use prost::Message as _;

use crate::kit::{Asked, Cx, Memo, ProfileId, Shared};
use crate::{NewAgentChoices, SettingsView};

/// Whether a device has said what an agent offers there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Offered {
    Asking,
    Said,
    /// It could not say: the agent starts on the device's defaults.
    Unavailable,
}

/// By device and agent, so a late answer is of the one it was asked of.
#[derive(Debug, Default)]
pub(super) struct Offers(BTreeMap<(Vec<u8>, String), Offer>);

#[derive(Debug, Default)]
struct Offer {
    asked: Option<Asked<wire::GetCatalogueResponse>>,
    /// What the device called its catalogue when it was asked, and how often
    /// it had come online: either moving is a reason to ask again.
    at: Option<(Option<Vec<u8>>, u64)>,
    said: Option<Said>,
}

#[derive(Debug)]
struct Said {
    catalogue: wire::Catalogue,
    chosen: Memo<NewAgentChoices, SettingsView>,
    afresh: Memo<(), SettingsView>,
}

impl Offers {
    /// Asks the device what each of its agents offers, and again when that
    /// has changed.
    pub(super) fn settle(
        &mut self,
        profile: &ProfileId,
        host: &wire::HostEntry,
        links: u64,
        cx: &mut Cx<'_>,
    ) {
        for provider in &host.providers {
            let key = (host.host_id().to_vec(), provider.provider.clone());
            let offer = self.0.entry(key).or_default();
            if let Some(answer) = cx.landed(&mut offer.asked) {
                // One that cannot be read again leaves what was said before.
                if let Ok(answer) = answer
                    && let Ok(catalogue) = wire::Catalogue::decode(answer.bytes.as_slice())
                {
                    offer.at = Some((Some(answer.hash), links));
                    offer.said = Some(Said {
                        catalogue,
                        chosen: Memo::default(),
                        afresh: Memo::default(),
                    });
                }
            }
            let stale = match &offer.at {
                None => true,
                Some((catalogue, at)) => {
                    *catalogue != provider.catalogue || (offer.said.is_none() && *at != links)
                }
            };
            if stale && host.reachable() {
                offer.asked = Some(cx.host(profile, host.host_id()).ask(
                    wire::GetCatalogueRequest {
                        provider: provider.provider.clone(),
                    },
                ));
                offer.at = Some((provider.catalogue.clone(), links));
            }
        }
    }

    fn of(&self, host: &[u8], agent: &str) -> Option<&Offer> {
        self.0.get(&(host.to_vec(), agent.to_owned()))
    }

    pub(super) fn catalogue(&self, host: &[u8], agent: &str) -> Option<&wire::Catalogue> {
        Some(&self.of(host, agent)?.said.as_ref()?.catalogue)
    }

    pub(super) fn state(&self, host: &[u8], agent: &str) -> Offered {
        match self.of(host, agent) {
            Some(offer) if offer.said.is_some() => Offered::Said,
            Some(offer) if offer.asked.is_none() && offer.at.is_some() => Offered::Unavailable,
            _ => Offered::Asking,
        }
    }

    /// The agent's settings with what is chosen marked; with nothing chosen,
    /// as it would start if it were picked now.
    pub(super) fn settings(
        &self,
        host: &[u8],
        agent: &str,
        chosen: Option<&NewAgentChoices>,
    ) -> Option<Shared<SettingsView>> {
        let said = self.of(host, agent)?.said.as_ref()?;
        let build = |chosen: &NewAgentChoices| {
            crate::new_agent_settings(&said.catalogue, chosen).explained(agent)
        };
        Some(match chosen {
            Some(chosen) => said.chosen.get(chosen.clone(), || build(chosen)),
            None => said.afresh.get((), || build(&NewAgentChoices::default())),
        })
    }
}
