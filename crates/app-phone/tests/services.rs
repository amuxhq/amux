//! What only the phone's platform and its installation do, as the core
//! decides it.

use app_core::accounts::{AccountsAct, Seller};
use app_core::buying::{BuyingStage, ProView, Unconfirmed};
use app_core::kit::{
    CloudCall, CloudWent, Effect, HostNews, LocalNetwork, NotificationKey, Notifying, PushDevice,
    PushTransport, SignedPurchase, StoreNews, StorePlan, SystemPage,
};
use app_core::network::{INSTALL_LINK, NetworkView, Sight};
use app_core::settings::Appearance;
use app_core::{Act, Offer, Why};
use app_phone::{PhoneConfig, PhoneCore, PhoneIntent, PhonePage};
use app_test::TestApp;
use app_world::World;

use crate::support::{Pocket, in_pocket, on_each_phone};

/// What the installation has been told of the sharing switches since this
/// was last asked.
fn sharing(p: &mut Pocket) -> Vec<(bool, bool)> {
    let effects = p.app.effects().into_iter();
    effects
        .filter_map(|effect| match effect {
            Effect::Sharing {
                telemetry,
                auto_reports,
            } => Some((telemetry, auto_reports)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_installation_shares_only_what_its_switches_say() {
    on_each_phone(|mut p| {
        // Told as the app starts, with no Settings on screen.
        assert_eq!(sharing(&mut p), [(true, false)]);
        p.go(PhoneIntent::Open(PhonePage::Settings));
        let settings = p.app.screen().pages.settings.clone();
        let lines = settings.and_then(|page| page.settings).expect("read");
        p.app.press(&lines.telemetry.flip);
        p.w.settle();
        assert_eq!(sharing(&mut p), [(false, false)]);
        // Nothing moved, nothing told.
        p.w.advance(5_000);
        p.w.settle();
        assert_eq!(sharing(&mut p), []);
        let mut p = p.killed();
        assert_eq!(sharing(&mut p), [(false, false)]);
    });
}

/// A phone with nothing paired and nothing around it.
fn alone(config: PhoneConfig) -> (World, TestApp<PhoneCore>) {
    let mut w = World::new(1);
    let phone = w.phone("phone");
    let app = w.attach_with::<PhoneCore>(phone, config);
    (w, app)
}

fn network(app: &TestApp<PhoneCore>) -> NetworkView {
    let network = app.screen().pages.network.clone();
    network.expect("a phone says what it sees of the network")
}

/// Whether the phone was last asked to look, and how often it was asked
/// since this was last asked.
fn browsing(app: &mut TestApp<PhoneCore>) -> Vec<bool> {
    let effects = app.effects().into_iter();
    effects
        .filter_map(|effect| match effect {
            Effect::Browse(on) => Some(on),
            _ => None,
        })
        .collect()
}

#[test]
fn a_phone_says_why_it_looks_on_the_network_before_the_system_asks() {
    for config in [PhoneConfig::iphone(), PhoneConfig::android()] {
        let (mut w, mut app) = alone(config.clone());
        app.host(HostNews::LocalNetwork(LocalNetwork::Unasked));
        w.settle();
        let Sight::Unexplained { look } = network(&app).sight else {
            panic!("{:?}", network(&app));
        };
        assert_eq!(browsing(&mut app), Vec::<bool>::new());
        app.press(&look);
        w.settle();
        assert_eq!(network(&app).sight, Sight::Looking);
        assert_eq!(browsing(&mut app), [true]);
        assert!(!network(&app).found_nothing);

        // Nothing answers: a code still pairs, and the link installs amux.
        w.advance(4_000);
        let view = network(&app);
        assert!(view.found_nothing);
        app.press(&view.send_link);
        w.settle();
        let shared = app.effects().into_iter();
        let shared: Vec<_> = shared
            .filter(|e| matches!(e, Effect::ShareText(_)))
            .collect();
        assert_eq!(shared, [Effect::ShareText(INSTALL_LINK.to_owned())]);

        // Only while somebody is in front.
        app.host(HostNews::Foreground(false));
        w.settle();
        assert_eq!(browsing(&mut app), [false]);

        // Read once is read for good.
        let mut app = w.relaunch_with(app, config);
        app.host(HostNews::LocalNetwork(LocalNetwork::Unasked));
        w.settle();
        assert_eq!(network(&app).sight, Sight::Looking);
        assert_eq!(browsing(&mut app), [true]);
    }
}

#[test]
fn a_phone_that_trusts_a_device_looks_without_saying_why() {
    for config in [PhoneConfig::iphone(), PhoneConfig::android()] {
        let mut p = in_pocket(config);
        p.host(HostNews::LocalNetwork(LocalNetwork::Unasked));
        assert_eq!(network(&p.app).sight, Sight::Looking);
        assert_eq!(browsing(&mut p.app), [true]);
    }
}

#[test]
fn what_stops_a_phone_looking_comes_with_what_puts_it_right() {
    on_each_phone(|mut p| {
        p.host(HostNews::LocalNetwork(LocalNetwork::Allowed));
        assert_eq!(browsing(&mut p.app), [true]);

        let settings = |p: &mut Pocket, seen, page| {
            p.host(HostNews::LocalNetwork(seen));
            let open = match network(&p.app).sight {
                Sight::Refused { open_settings } | Sight::NoNetwork { open_settings } => {
                    open_settings
                }
                other => panic!("{other:?}"),
            };
            p.app.press(&open);
            p.w.settle();
            let effects = p.app.effects();
            assert!(effects.contains(&Effect::OpenSettings(page)), "{effects:?}");
            assert!(!effects.iter().any(|e| matches!(e, Effect::Browse(_))));
        };
        settings(&mut p, LocalNetwork::Denied, SystemPage::App);
        settings(&mut p, LocalNetwork::Off, SystemPage::WiFi);

        p.host(HostNews::LocalNetwork(LocalNetwork::Failed));
        let Sight::Failed { look_again } = network(&p.app).sight else {
            panic!("{:?}", network(&p.app));
        };
        p.app.press(&look_again);
        p.w.settle();
        assert_eq!(browsing(&mut p.app), [false, true]);
    });
}

const ADA: &str = "ada@example.com";

fn device() -> PushDevice {
    PushDevice {
        transport: PushTransport::Apns,
        sandbox: false,
        token: "f00d".into(),
    }
}

/// What the platform and the account service were asked of notifications
/// since this was last asked.
fn notifying(p: &mut Pocket) -> Vec<Effect> {
    let effects = p.app.effects().into_iter();
    effects
        .filter(|effect| {
            matches!(
                effect,
                Effect::ReadPushToken
                    | Effect::AskToNotify
                    | Effect::NotificationKey { .. }
                    | Effect::ForgetNotificationKey { .. }
                    | Effect::WantNotifications { .. }
                    | Effect::RegisterDevice { .. }
                    | Effect::RemoveDevice { .. }
                    | Effect::OpenSettings(_)
            )
        })
        .collect()
}

/// A phone signed in to an account with Pro, its notifications registered.
fn registered(config: PhoneConfig) -> Pocket {
    let mut p = in_pocket(config);
    p.phone.sign_in(ADA);
    p.w.at_account(ADA, |account| account.pays = true);
    p.w.settle();
    let (profile, host) = (p.profile().0, p.phone.host_id());
    p.app.effects();
    p.host(HostNews::Notifying(Notifying::Allowed));
    let asked = Effect::NotificationKey {
        host: host.clone(),
        make: false,
    };
    assert_eq!(notifying(&mut p), [Effect::ReadPushToken, asked]);
    p.host(HostNews::PushToken(device()));
    let key = |key| HostNews::NotificationKey {
        host: host.clone(),
        key,
    };
    p.host(key(NotificationKey::None));
    let make = Effect::NotificationKey {
        host: host.clone(),
        make: true,
    };
    assert_eq!(notifying(&mut p), [make]);
    p.host(key(NotificationKey::Held(vec![7; 32])));
    let told = Effect::WantNotifications {
        profile: profile.clone(),
        key: Some(vec![7; 32]),
    };
    let register = Effect::RegisterDevice {
        profile: profile.clone(),
        host: host.clone(),
        device: device(),
    };
    assert_eq!(notifying(&mut p), [told, register]);
    p.host(HostNews::Cloud {
        call: CloudCall::RegisterDevice(profile),
        went: CloudWent::Done,
    });
    assert_eq!(notifying(&mut p), []);
    p
}

#[test]
fn an_account_with_pro_has_its_notifications_registered_once() {
    on_each_phone(|p| {
        let mut p = registered(p.config);
        // Coming back to the front asks nothing again.
        p.host(HostNews::Foreground(false));
        p.host(HostNews::Foreground(true));
        p.host(HostNews::Notifying(Notifying::Allowed));
        assert_eq!(notifying(&mut p), []);
    });
}

#[test]
fn signing_out_takes_notifications_away_while_the_sign_in_still_works() {
    on_each_phone(|p| {
        let mut p = registered(p.config);
        let (profile, host) = (p.profile(), p.phone.host_id());
        p.go(Act::Accounts(AccountsAct::SignOut(profile.clone())));
        let withdrawn = [
            Effect::WantNotifications {
                profile: profile.0.clone(),
                key: None,
            },
            Effect::ForgetNotificationKey { host: host.clone() },
            Effect::RemoveDevice {
                profile: profile.0.clone(),
                host,
            },
        ];
        assert_eq!(notifying(&mut p), withdrawn);
        assert_eq!(p.phone.signed_in_as().as_deref(), Some(ADA));
        p.host(HostNews::Cloud {
            call: CloudCall::RemoveDevice(profile.0),
            went: CloudWent::Done,
        });
        assert_eq!(p.phone.signed_in_as(), None);
    });
}

#[test]
fn an_account_without_pro_has_a_key_left_from_before_taken_away() {
    on_each_phone(|mut p| {
        p.phone.sign_in(ADA);
        let (profile, host) = (p.profile().0, p.phone.host_id());
        p.host(HostNews::Notifying(Notifying::Allowed));
        p.host(HostNews::PushToken(device()));
        p.app.effects();
        p.host(HostNews::NotificationKey {
            host: host.clone(),
            key: NotificationKey::Held(vec![7; 32]),
        });
        let withdrawn = [
            Effect::WantNotifications {
                profile: profile.clone(),
                key: None,
            },
            Effect::ForgetNotificationKey { host: host.clone() },
            Effect::RemoveDevice { profile, host },
        ];
        assert_eq!(notifying(&mut p), withdrawn);
    });
}

#[test]
fn the_phone_asks_to_notify_once_and_then_sends_the_person_to_its_settings() {
    on_each_phone(|mut p| {
        p.phone.sign_in(ADA);
        p.w.at_account(ADA, |account| account.pays = true);
        p.w.settle();
        p.host(HostNews::Notifying(Notifying::NotAsked));
        let view = p.app.screen().pages.notifications.clone().unwrap();
        assert!(view.offer);
        p.app.effects();
        p.app.press(&view.turn_on);
        p.w.settle();
        assert_eq!(notifying(&mut p), [Effect::AskToNotify]);

        p.host(HostNews::Notifying(Notifying::Denied));
        let view = p.app.screen().pages.notifications.clone().unwrap();
        assert!(!view.offer);
        p.app.press(&view.turn_on);
        p.w.settle();
        let settings = Effect::OpenSettings(SystemPage::Notifications);
        assert_eq!(notifying(&mut p), [settings]);

        p.host(HostNews::Notifying(Notifying::Allowed));
        let view = p.app.screen().pages.notifications.clone().unwrap();
        assert_eq!(view.turn_on, Offer::Hidden);
    });
}

fn plans() -> Vec<StorePlan> {
    let plan = |product: &str, yearly, price: &str| StorePlan {
        product: product.into(),
        yearly,
        price: price.into(),
        saving: None,
    };
    vec![
        plan("amux_pro_monthly", false, "£7.99"),
        plan("amux_pro_yearly", true, "£79.99"),
    ]
}

fn purchase() -> SignedPurchase {
    SignedPurchase {
        store: Seller::AppStore,
        id: "2000000001".into(),
        product: "amux_pro_yearly".into(),
        signed: "eyJhbGciOi.signed.by-the-store".into(),
    }
}

fn pro_page(p: &Pocket) -> ProView {
    let page = p.app.screen().pages.pro.clone();
    page.expect("the page that sells Pro is on screen")
}

/// What the store and the account service were asked since this was last
/// asked.
fn buying(p: &mut Pocket) -> Vec<Effect> {
    let effects = p.app.effects().into_iter();
    effects
        .filter(|effect| {
            matches!(
                effect,
                Effect::StorePlans
                    | Effect::Buy { .. }
                    | Effect::RestorePurchases
                    | Effect::FinishPurchase { .. }
                    | Effect::RecordPurchase { .. }
                    | Effect::RefreshEntitlement { .. }
                    | Effect::OpenUrl(_)
            )
        })
        .collect()
}

/// A signed-in phone on the page that sells Pro, its plans read.
fn at_the_store(config: PhoneConfig) -> Pocket {
    let mut p = in_pocket(config);
    p.phone.sign_in(ADA);
    p.w.settle();
    p.app.effects();
    p.go(Act::Accounts(AccountsAct::GetPro(p.profile())));
    assert_eq!(p.stack().last(), Some(&PhonePage::Pro));
    assert_eq!(buying(&mut p), [Effect::StorePlans]);
    p.host(HostNews::Store(StoreNews::Plans(plans())));
    p
}

#[test]
fn a_purchase_is_recorded_before_the_store_finishes_it_and_pro_is_read_at_once() {
    on_each_phone(|p| {
        let mut p = at_the_store(p.config);
        let profile = p.profile().0;
        let page = pro_page(&p);
        let chosen: Vec<_> = page
            .plans
            .unwrap()
            .into_iter()
            .filter(|line| line.chosen)
            .collect();
        assert!(chosen[0].plan.yearly, "yearly is chosen first");
        p.app.press(&page.buy);
        p.w.settle();
        let buy = Effect::Buy {
            product: "amux_pro_yearly".into(),
        };
        assert_eq!(buying(&mut p), [buy]);
        assert_eq!(pro_page(&p).stage, BuyingStage::Buying);
        assert_eq!(pro_page(&p).buy, Offer::Disabled(Why::Working));

        p.host(HostNews::Store(StoreNews::Bought(purchase())));
        let record = Effect::RecordPurchase {
            profile: profile.clone(),
            purchase: purchase(),
        };
        assert_eq!(buying(&mut p), [record]);
        assert_eq!(pro_page(&p).stage, BuyingStage::Confirming);

        p.w.at_account(ADA, |account| account.pays = true);
        let recorded = CloudCall::RecordPurchase(profile.clone(), purchase().id);
        p.host(HostNews::Cloud {
            call: recorded,
            went: CloudWent::Done,
        });
        let finish = Effect::FinishPurchase { id: purchase().id };
        let refresh = Effect::RefreshEntitlement {
            profile: profile.clone(),
        };
        assert_eq!(buying(&mut p), [finish, refresh]);
        p.host(HostNews::Cloud {
            call: CloudCall::RefreshEntitlement(profile),
            went: CloudWent::Done,
        });
        let page = pro_page(&p);
        assert_eq!(page.stage, BuyingStage::Pro);
        assert_eq!((page.buy, page.restore), (Offer::Hidden, Offer::Hidden));
    });
}

#[test]
fn a_purchase_the_service_has_not_taken_is_held_and_offered_again() {
    on_each_phone(|p| {
        let mut p = at_the_store(p.config);
        let profile = p.profile().0;
        let recorded = CloudCall::RecordPurchase(profile.clone(), purchase().id);
        // Approved later, as a parent's approval is: nothing pressed.
        p.host(HostNews::Store(StoreNews::Bought(purchase())));
        buying(&mut p);
        p.host(HostNews::Cloud {
            call: recorded.clone(),
            went: CloudWent::Unreached("offline".into()),
        });
        let page = pro_page(&p);
        assert_eq!(
            page.stage,
            BuyingStage::Unconfirmed(Unconfirmed::Unreachable)
        );
        assert_eq!(page.buy, Offer::Hidden, "buying again would charge twice");
        assert_eq!(buying(&mut p), [], "nothing is finished with the store");

        p.app.press(&page.retry);
        p.w.settle();
        let record = Effect::RecordPurchase {
            profile: profile.clone(),
            purchase: purchase(),
        };
        assert_eq!(buying(&mut p), [record]);
        p.host(HostNews::Cloud {
            call: recorded,
            went: CloudWent::Done,
        });
        buying(&mut p);
        // The service took it, and the account has no Pro yet.
        let refreshed = CloudCall::RefreshEntitlement(profile.clone());
        p.host(HostNews::Cloud {
            call: refreshed,
            went: CloudWent::Done,
        });
        let page = pro_page(&p);
        assert_eq!(
            page.stage,
            BuyingStage::Unconfirmed(Unconfirmed::SwitchingOn)
        );
        p.app.press(&page.retry);
        p.w.settle();
        assert_eq!(buying(&mut p), [Effect::RefreshEntitlement { profile }]);
    });
}

#[test]
fn what_the_store_says_of_a_purchase_that_did_not_happen_is_shown() {
    on_each_phone(|p| {
        let mut p = at_the_store(p.config);
        for (news, stage) in [
            (StoreNews::Cancelled, BuyingStage::Ready),
            (StoreNews::Pending, BuyingStage::AwaitingApproval),
            (StoreNews::NothingToRestore, BuyingStage::NothingToRestore),
            (
                StoreNews::Failed("no".into()),
                BuyingStage::Failed("no".into()),
            ),
        ] {
            let restore = pro_page(&p).restore;
            p.app.press(&restore);
            p.w.settle();
            assert_eq!(buying(&mut p), [Effect::RestorePurchases]);
            p.host(HostNews::Store(news));
            assert_eq!(pro_page(&p).stage, stage);
        }
    });
}

#[test]
fn how_the_phone_is_drawn_is_kept_on_it() {
    on_each_phone(|mut p| {
        let appearance = |p: &Pocket| p.app.screen().pages.appearance.clone().unwrap();
        assert_eq!(appearance(&p).wearing, Appearance::System);
        let dark = appearance(&p).choices[2].clone();
        assert_eq!(dark.appearance, Appearance::Dark);
        p.app.press(&dark.choose);
        p.w.settle();
        assert_eq!(appearance(&p).wearing, Appearance::Dark);
        let p = p.killed();
        assert_eq!(appearance(&p).wearing, Appearance::Dark);
    });
}
