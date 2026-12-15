//! Runs of the phone, on the iPhone and on Android.

use app_core::accounts::AccountsAct;
use app_core::{Act, Tool};
use app_phone::{PhoneConfig, PhoneCore, PhoneIntent, PhonePage, Tab};
use app_world::seeds::{Walk, Walker};
use wire::ByteKey;

/// Things that happen in one seed's run: few, as 2,000 seeds of each app
/// run with every change, and a block of seeds shares one world, so each
/// run goes on from where the one before it left off.
const STEPS: usize = 8;

/// What only a phone does: tabs, pages on a stack, and going back.
fn in_hand(walk: &mut Walk<PhoneCore>) -> Option<PhoneIntent> {
    let chat = walk.chat();
    let intent = match walk.rng.below(9) {
        0 | 1 => PhoneIntent::Open(PhonePage::Chat(chat?)),
        2 => PhoneIntent::Open(PhonePage::Message(chat?)),
        3 => {
            let tools = [
                Tool::Card,
                Tool::Review,
                Tool::Files,
                Tool::Terminal(0),
                Tool::Previews,
            ];
            PhoneIntent::Open(PhonePage::Tool(chat?, walk.pick(&tools)?))
        }
        4 => {
            let pages = [PhonePage::Usage, PhonePage::NewAgent, PhonePage::Settings];
            PhoneIntent::Open(walk.pick(&pages)?)
        }
        5 => PhoneIntent::Tab(walk.pick(&[Tab::Agents, Tab::Devices])?),
        6 => PhoneIntent::Accounts,
        _ => PhoneIntent::Leave(walk.rng.below(8) as u64),
    };
    Some(intent)
}

/// The phone's own account, as it is set up.
fn signed_in(walk: &mut Walk<PhoneCore>) {
    let profile = ByteKey(walk.here.profile());
    walk.app
        .press_stale(Act::Accounts(AccountsAct::Switch(profile)));
    walk.w.settle();
}

fn walk(config: PhoneConfig, seeds: std::ops::Range<u64>) {
    let walker = Walker {
        phone: true,
        config,
        start: signed_in,
        steps: STEPS,
        own: in_hand,
    };
    walker.walk(seeds);
}

#[test]
fn iphone_seeds_0_to_500() {
    walk(PhoneConfig::iphone(), 0..500);
}

#[test]
fn iphone_seeds_500_to_1000() {
    walk(PhoneConfig::iphone(), 500..1000);
}

#[test]
fn iphone_seeds_1000_to_1500() {
    walk(PhoneConfig::iphone(), 1000..1500);
}

#[test]
fn iphone_seeds_1500_to_2000() {
    walk(PhoneConfig::iphone(), 1500..2000);
}

#[test]
fn android_seeds_0_to_500() {
    walk(PhoneConfig::android(), 0..500);
}

#[test]
fn android_seeds_500_to_1000() {
    walk(PhoneConfig::android(), 500..1000);
}

#[test]
fn android_seeds_1000_to_1500() {
    walk(PhoneConfig::android(), 1000..1500);
}

#[test]
fn android_seeds_1500_to_2000() {
    walk(PhoneConfig::android(), 1500..2000);
}
