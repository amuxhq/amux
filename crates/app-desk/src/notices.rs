//! Telling a person who is not looking at amux that a device asks to pair,
//! and the app that was opened only for that.

use std::collections::BTreeSet;

use app_core::accounts::AccountsAct;
use app_core::devices::DevicesAct;
use app_core::kit::{Cx, Effect, Have, ProfileId, Told};
use app_core::{Act, Body, ByteKey};

use crate::DeskIntent;
use crate::menus::ready;
use crate::place::{Place, Rail, Window};
use crate::screen::DeskNotice;

/// The asks told to the person outside the app.
#[derive(Debug, Default)]
pub(crate) struct Notices {
    /// Every ask listed when last settled, by its token: one not among them
    /// is new.
    seen: BTreeSet<Vec<u8>>,
    /// Those that came while no window of the app's was in front, and still
    /// wait.
    told: BTreeSet<Vec<u8>>,
    /// The app is going: nothing more is told, and what was is taken back.
    quitting: bool,
    /// Devices paired here, until the list says whether each is a phone.
    paired: Vec<(ProfileId, Vec<u8>)>,
}

/// The asks nobody here has said yes to: each one's token, profile and
/// device.
fn waiting(told: &Told) -> Vec<(Vec<u8>, ProfileId, Vec<u8>)> {
    let asks = told.pairing_asks().newest();
    let asks = asks.into_iter().flat_map(|told| told.asks.iter());
    let asks = asks.filter(|ask| !ask.answered);
    asks.map(|ask| {
        let host = ask.peer.as_ref().map(|peer| peer.host_id.clone());
        (
            ask.token.clone(),
            ask.profile_id.clone(),
            host.unwrap_or_default(),
        )
    })
    .collect()
}

impl Place {
    /// What is told outside the app follows the asks: a new one is told to
    /// a person not looking at amux, and one over or answered is told no
    /// longer. An app opened only for an ask quits once none waits, unless
    /// a window of its was shown meanwhile.
    pub(crate) fn settle_notices(&mut self, cx: &mut Cx<'_>) {
        let told = cx.told();
        let in_front = cx.facts().active && self.main;
        let waiting: BTreeSet<Vec<u8>> = waiting(told).into_iter().map(|ask| ask.0).collect();
        let notices = &mut self.notices;
        // While the asks are not read, nothing is new and nothing is over.
        if let Some(asks) = told.pairing_asks().newest() {
            for token in &waiting {
                if !notices.seen.contains(token) && !in_front && !notices.quitting {
                    notices.told.insert(token.clone());
                }
            }
            notices.seen = asks.asks.iter().map(|ask| ask.token.clone()).collect();
            notices.told.retain(|token| waiting.contains(token));
        }
        let known = matches!(told.pairing_asks(), Have::Have(_));
        // The system asks only the first time; from then on a device can
        // ask while nobody looks at this computer.
        let mut phone = false;
        notices.paired.retain(|(profile, host)| {
            let fleet = told.fleet(profile).newest();
            let Some(entry) = fleet.and_then(|fleet| fleet.host(host)) else {
                return true;
            };
            phone |= entry.platform().is_phone();
            false
        });
        if phone {
            cx.effect(Effect::AskToNotify);
        }
        if self.for_ask && known && waiting.is_empty() {
            self.for_ask = false;
            cx.effect(Effect::Quit);
        }
    }

    pub(crate) fn paired_here(&mut self, profile: ProfileId, host: Vec<u8>) {
        self.notices.paired.push((profile, host));
    }

    pub(crate) fn quitting(&mut self) {
        self.notices.quitting = true;
        self.notices.told.clear();
    }

    /// Opens what a notice was about: the device's page in the profile it
    /// asked, with its question while that waits.
    pub(crate) fn open_ask(
        &mut self,
        body: &mut Body,
        profile: ByteKey,
        host: ByteKey,
        cx: &mut Cx<'_>,
    ) {
        self.for_ask = false;
        if body.accounts.current() != Some(&profile.0) {
            body.act(Act::Accounts(AccountsAct::Switch(profile.clone())), cx);
        }
        (self.main, self.window) = (true, Window::Main);
        self.show(Rail::Devices);
        let mut asks = waiting(cx.told()).into_iter();
        let ask = asks.find(|(_, asked, from)| *asked == profile.0 && *from == host.0);
        let token = ask.map(|(token, ..)| token);
        let devices = |act| Act::Devices(profile.clone(), act);
        body.act(devices(DevicesAct::Open(host.clone())), cx);
        if let Some(token) = token {
            self.notices.told.remove(&token);
            body.act(devices(DevicesAct::Pair(host)), cx);
        }
    }

    pub(crate) fn notices(&self, body: &Body, told: &Told) -> Vec<DeskNotice> {
        let all = waiting(told);
        let asks = body.devices_around(told).asks.into_iter();
        let asks = asks.filter(|ask| self.notices.told.contains(&ask.token.0));
        asks.filter_map(|ask| {
            let (.., host) = all
                .iter()
                .find(|(token, ..)| *token == ask.token.0)?
                .clone();
            let open = DeskIntent::OpenAsk {
                profile: ask.profile.clone(),
                host: ByteKey(host),
            };
            Some(DeskNotice {
                ask,
                open: ready(open),
            })
        })
        .collect()
    }
}
