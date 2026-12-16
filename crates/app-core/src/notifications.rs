//! A phone's notifications: whether the system lets the app notify, and
//! each profile's registration, which is three things kept together or
//! not at all. The platform holds a key per host where what decrypts a
//! push can read it; the profile's installation is told its public half,
//! which its hosts seal pushes to; and the account service holds where the
//! platform's push service reaches this device.
//!
//! Notifications are for accounts with Pro: the relay is what reaches a
//! host from away, so anybody else would be told of something they cannot
//! act on. An account not yet heard from is unknown rather than unwanted:
//! taking its notifications away would lose them at every start.
//!
//! A held key is what says a profile was registered, across starts: the
//! installation forgets it at every stop and the service cannot be asked.
//! So a held key is said first, whatever else is still unknown, since a
//! host that reads this phone's entry without it stops pushing to it.
//! Taking notifications away goes through whatever fails: with the key
//! forgotten and unsaid, a registration left behind receives nothing a
//! host could seal.

use std::collections::{BTreeMap, BTreeSet};

use crate::accounts::Standing;
use crate::kit::{
    CloudCall, CloudWent, Cx, Effect, Have, NotificationKey, Notifying, ProfileId, SystemPage,
};
use crate::{Act, Offer};

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NotificationsAct {
    /// The system's question while it has not asked, its settings after:
    /// an app may ask once.
    TurnOn,
}

/// Whether the app may notify, wherever that is said.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NotificationsView {
    pub notifying: Notifying,
    /// Hidden while they are on.
    pub turn_on: Offer,
    /// Offered above the agents: never asked, and the account in front has
    /// what a push needs.
    pub offer: bool,
}

#[derive(Debug, Default)]
pub struct Notifications {
    /// What the platform said of each host's key; absent is never asked.
    keys: BTreeMap<Vec<u8>, Key>,
    profiles: BTreeMap<ProfileId, Registration>,
    /// The permission the token was last asked for under.
    token_asked: bool,
    foreground: bool,
}

#[derive(Debug, PartialEq)]
enum Key {
    Asked,
    Held(Vec<u8>),
    None,
    /// What holds it cannot be read now, as before the first unlock: that
    /// says nothing of whether one is held, and making one would strand
    /// every host that holds the old.
    Unreadable,
}

/// What this start has said of one profile.
#[derive(Debug, Default)]
struct Registration {
    /// The profile's own host, whose key it is.
    host: Vec<u8>,
    /// The key its installation was told, or that it wants none.
    said: Option<Option<Vec<u8>>>,
    /// The token the service holds for it.
    registered: Option<String>,
    /// The token being registered.
    registering: Option<String>,
    /// A call to the service is out.
    calling: bool,
    /// The last registration failed; it is tried again as the app comes to
    /// the front.
    failed: bool,
}

impl Notifications {
    pub fn act(&mut self, act: NotificationsAct, cx: &mut Cx<'_>) {
        match act {
            NotificationsAct::TurnOn => match cx.facts().notifying {
                Some(Notifying::NotAsked) => cx.effect(Effect::AskToNotify),
                Some(Notifying::Denied) => {
                    cx.effect(Effect::OpenSettings(SystemPage::Notifications));
                }
                Some(Notifying::Allowed) | None => {}
            },
        }
    }

    /// Whether a profile's notifications are still being taken away, which
    /// asks the service with the sign-in it is about to lose.
    pub fn holds(&self, profile: &ProfileId) -> bool {
        self.profiles
            .get(profile)
            .is_some_and(|one| one.calling || self.keys.get(&one.host) == Some(&Key::Asked))
    }

    /// `leaving` are the profiles about to sign out or be taken off, whose
    /// notifications go first.
    pub fn settle(&mut self, leaving: &BTreeSet<ProfileId>, cx: &mut Cx<'_>) {
        // Only a phone says whether it may notify.
        let Some(notifying) = cx.facts().notifying else {
            return;
        };
        for (host, key) in cx.notification_keys() {
            let key = match key {
                NotificationKey::Held(public) => Key::Held(public),
                NotificationKey::None => Key::None,
                NotificationKey::Unreadable => Key::Unreadable,
            };
            self.keys.insert(host, key);
        }
        let calls = |call: &CloudCall| {
            matches!(
                call,
                CloudCall::RegisterDevice(_) | CloudCall::RemoveDevice(_)
            )
        };
        for (call, went) in cx.cloud_news(calls) {
            let (CloudCall::RegisterDevice(profile) | CloudCall::RemoveDevice(profile)) = &call
            else {
                continue;
            };
            let Some(one) = self.profiles.get_mut(profile) else {
                continue;
            };
            one.calling = false;
            if let CloudCall::RegisterDevice(_) = call {
                match went {
                    CloudWent::Done => one.registered = one.registering.take(),
                    CloudWent::SignedOut | CloudWent::Unreached(_) | CloudWent::Refused(_) => {
                        one.failed = true;
                    }
                }
            }
        }
        // Everything that failed is tried again as the app comes forward.
        let foreground = cx.facts().foreground;
        if foreground && !self.foreground {
            for one in self.profiles.values_mut() {
                one.failed = false;
            }
        }
        self.foreground = foreground;
        let allowed = notifying == Notifying::Allowed;
        if allowed && !self.token_asked {
            cx.effect(Effect::ReadPushToken);
        }
        self.token_asked = allowed;

        let Have::Have(told) = cx.told().profiles() else {
            return;
        };
        let listed: Vec<_> = told
            .profiles
            .iter()
            .map(|profile| {
                let fleet = cx.told().fleet(&profile.id).newest();
                let host = fleet.and_then(|fleet| Some(fleet.here()?.host_id().to_vec()));
                (profile.id.clone(), host, Standing::of(profile))
            })
            .collect();
        self.profiles
            .retain(|id, one| one.calling || listed.iter().any(|(listed, ..)| listed == id));
        for (profile, host, standing) in listed {
            let Some(host) = host else { continue };
            let wanted = match standing {
                _ if leaving.contains(&profile) || !allowed => Some(false),
                Standing::Pro => Some(true),
                Standing::NoAccount | Standing::SignedOut | Standing::Free => Some(false),
                Standing::Connecting
                | Standing::Retrying
                | Standing::SignInAgain
                | Standing::NeedsUpdate => None,
            };
            self.settle_one(profile, host, wanted, cx);
        }
    }

    fn settle_one(
        &mut self,
        profile: ProfileId,
        host: Vec<u8>,
        wanted: Option<bool>,
        cx: &mut Cx<'_>,
    ) {
        let key = self.keys.entry(host.clone()).or_insert_with(|| {
            cx.effect(Effect::NotificationKey {
                host: host.clone(),
                make: false,
            });
            Key::Asked
        });
        let one = self.profiles.entry(profile.clone()).or_default();
        one.host.clone_from(&host);
        match (wanted, &*key) {
            (_, Key::Asked | Key::Unreadable) => {}
            (None, Key::None) => {}
            (None, Key::Held(public)) => tell(&profile, one, Some(public.clone()), cx),
            (Some(true), Key::None) => {
                cx.effect(Effect::NotificationKey {
                    host: host.clone(),
                    make: true,
                });
                *key = Key::Asked;
            }
            (Some(true), Key::Held(public)) => {
                tell(&profile, one, Some(public.clone()), cx);
                let token = cx.facts().push.clone();
                let Some(device) = token else { return };
                if one.calling || one.failed || one.registered.as_ref() == Some(&device.token) {
                    return;
                }
                one.calling = true;
                one.registering = Some(device.token.clone());
                cx.effect(Effect::RegisterDevice {
                    profile,
                    host,
                    device,
                });
            }
            (Some(false), _) => {
                let held = matches!(key, Key::Held(_));
                let said = matches!(one.said, Some(Some(_)));
                if one.calling || !(held || said || one.registered.is_some()) {
                    return;
                }
                tell(&profile, one, None, cx);
                one.registered = None;
                if held {
                    cx.effect(Effect::ForgetNotificationKey { host: host.clone() });
                    *key = Key::None;
                }
                one.calling = true;
                cx.effect(Effect::RemoveDevice { profile, host });
            }
        }
    }

    /// None where nothing says whether the app may notify, as on a
    /// computer. `pro` is whether the account in front has Pro.
    pub fn view(&self, notifying: Option<Notifying>, pro: bool) -> Option<NotificationsView> {
        let notifying = notifying?;
        Some(NotificationsView {
            notifying,
            turn_on: match notifying {
                Notifying::Allowed => Offer::Hidden,
                _ => Offer::Ready(Act::Notifications(NotificationsAct::TurnOn)),
            },
            offer: notifying == Notifying::NotAsked && pro,
        })
    }
}

/// Tells the profile's installation the key, or that it wants none, once.
fn tell(profile: &ProfileId, one: &mut Registration, key: Option<Vec<u8>>, cx: &mut Cx<'_>) {
    if one.said.as_ref() == Some(&key) {
        return;
    }
    one.said = Some(key.clone());
    cx.effect(Effect::WantNotifications {
        profile: profile.clone(),
        key,
    });
}
