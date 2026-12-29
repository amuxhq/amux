//! Looking for devices on the local network, where only the phone's own
//! system may look: when it looks, what stops it, and what the person can
//! do about that.
//!
//! The iPhone asks the person the first time an app looks, and an app that
//! was refused can never ask again, so the app says why it looks before it
//! first does. A phone that already trusts a device has been through that.

use std::collections::HashSet;

use crate::kit::{Cx, Effect, LocalNetwork, Ms, ProfileId, SystemPage, Told};
use crate::{Act, DevicePlace, Offer};

/// Kept on the device once the person has read why amux looks.
const EXPLAINED: &str = "local-network-explained";

/// How long the phone looks before it says it has found nothing: a device
/// on the network answers well inside it.
const PATIENCE_MS: Ms = 4_000;

/// amux.sh's install page: on a Mac the app first and the terminal's
/// command second, on Linux or Windows that platform's command.
pub const INSTALL_LINK: &str = "https://amux.sh/get";

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NetworkAct {
    /// The person read why amux looks, and lets it.
    Look,
    /// After the system would not look.
    LookAgain,
    /// To the system's settings that let amux look.
    OpenSettings,
    /// Shows the ways to a device that looking has not found.
    OtherWays,
    /// Sends the person the link that installs amux on a computer.
    SendLink,
}

/// What a phone can see of the network it is on.
#[derive(Clone, Debug, PartialEq)]
pub struct NetworkView {
    pub sight: Sight,
    /// It has looked for a while, and the profile in front was offered no
    /// device to pair with: a code shown on the computer still pairs.
    pub found_nothing: bool,
    /// The ways to a device that looking has not found are shown.
    pub other_ways: bool,
    pub show_other_ways: Offer,
    pub send_link: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sight {
    /// Why amux looks at the network, before the system asks.
    Unexplained {
        look: Offer,
    },
    Looking,
    /// Nobody let amux look: only the system's settings undo it.
    Refused {
        open_settings: Offer,
    },
    /// Wi-Fi is off, or joins no network.
    NoNetwork {
        open_settings: Offer,
    },
    /// The system would not look.
    Failed {
        look_again: Offer,
    },
}

#[derive(Debug, Default)]
pub struct Network {
    explained: Kept,
    /// Whether the system was last asked to look.
    browsing: bool,
    /// When it began to look.
    since: Option<Ms>,
    found_nothing: bool,
    other_ways: bool,
}

#[derive(Debug, Default, PartialEq)]
enum Kept {
    #[default]
    Unasked,
    Asked,
    Read(bool),
}

impl Network {
    pub fn act(&mut self, act: NetworkAct, cx: &mut Cx<'_>) {
        match act {
            NetworkAct::Look => {
                self.explained = Kept::Read(true);
                cx.effect(Effect::Keep {
                    name: EXPLAINED.to_owned(),
                    bytes: Some(vec![1]),
                });
            }
            NetworkAct::LookAgain => {
                if self.browsing {
                    cx.effect(Effect::Browse(false));
                    cx.effect(Effect::Browse(true));
                    self.since = Some(cx.now);
                    self.found_nothing = false;
                }
            }
            NetworkAct::OpenSettings => {
                let page = match cx.facts().local_network {
                    Some(LocalNetwork::Off) => SystemPage::WiFi,
                    _ => SystemPage::App,
                };
                cx.effect(Effect::OpenSettings(page));
            }
            NetworkAct::OtherWays => self.other_ways = true,
            NetworkAct::SendLink => cx.effect(Effect::ShareText(INSTALL_LINK.to_owned())),
        }
    }

    /// `front` is the profile in front, whose devices are the ones found.
    pub fn settle(&mut self, front: Option<&ProfileId>, cx: &mut Cx<'_>) {
        // Only a phone says what it sees of the network.
        let Some(seen) = cx.facts().local_network else {
            return;
        };
        if self.explained == Kept::Unasked {
            cx.effect(Effect::ReadKept {
                name: EXPLAINED.to_owned(),
            });
            self.explained = Kept::Asked;
        }
        if let Some(bytes) = cx.kept(EXPLAINED) {
            self.explained = Kept::Read(bytes.is_some());
        }
        if self.explained == Kept::Read(false)
            && seen == LocalNetwork::Unasked
            && paired_anywhere(cx.told())
        {
            self.act(NetworkAct::Look, cx);
        }
        // It goes on looking whatever stops it, so it sees again as soon
        // as it may: the person turns it on in the system's settings, or
        // joins a network.
        let may = seen != LocalNetwork::Unasked || self.explained == Kept::Read(true);
        let browse = may && cx.facts().foreground;
        if browse != self.browsing {
            self.browsing = browse;
            cx.effect(Effect::Browse(browse));
            self.since = browse.then_some(cx.now);
            self.found_nothing = false;
        }
        if let Some(since) = self.since {
            if cx.now >= since + PATIENCE_MS {
                self.found_nothing = !front.is_some_and(|front| offered(front, cx.told()));
            } else {
                cx.wake(since + PATIENCE_MS);
            }
        }
    }

    /// None where nothing says what is seen of the network, as on a
    /// computer, or before what was kept is read.
    pub fn view(&self, seen: Option<LocalNetwork>) -> Option<NetworkView> {
        let seen = seen?;
        let Kept::Read(explained) = self.explained else {
            return None;
        };
        let of = |act| Offer::Ready(Act::Network(act));
        let sight = match seen {
            LocalNetwork::Unasked if !explained => Sight::Unexplained {
                look: of(NetworkAct::Look),
            },
            LocalNetwork::Unasked | LocalNetwork::Allowed => Sight::Looking,
            LocalNetwork::Denied => Sight::Refused {
                open_settings: of(NetworkAct::OpenSettings),
            },
            LocalNetwork::Off => Sight::NoNetwork {
                open_settings: of(NetworkAct::OpenSettings),
            },
            LocalNetwork::Failed => Sight::Failed {
                look_again: of(NetworkAct::LookAgain),
            },
        };
        Some(NetworkView {
            sight,
            found_nothing: self.found_nothing,
            other_ways: self.found_nothing || self.other_ways,
            show_other_ways: of(NetworkAct::OtherWays),
            send_link: of(NetworkAct::SendLink),
        })
    }
}

/// Whether any profile here trusts a device but itself.
fn paired_anywhere(told: &Told) -> bool {
    told.fleets()
        .any(|profile| places(profile, told).any(|place| place == DevicePlace::Paired))
}

/// Whether the profile is offered a device to pair with.
fn offered(profile: &ProfileId, told: &Told) -> bool {
    places(profile, told).any(|place| place == DevicePlace::Ready)
}

fn places<'a>(profile: &ProfileId, told: &'a Told) -> impl Iterator<Item = DevicePlace> + 'a {
    let fleet = told.fleet(profile).newest();
    let devices = fleet.map_or_else(Vec::new, |fleet| {
        let here = fleet.here().map_or(&[][..], |here| here.host_id());
        crate::devices(fleet, here, &HashSet::new())
    });
    devices.into_iter().map(|device| device.place)
}
