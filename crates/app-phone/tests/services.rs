//! What only the phone's platform and its installation do, as the core
//! decides it.

use app_core::kit::{Effect, HostNews, LocalNetwork, SystemPage};
use app_core::network::{INSTALL_LINK, NetworkView, Sight};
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
        let shared: Vec<_> = shared.filter(|e| matches!(e, Effect::ShareText(_))).collect();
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
