//! What only the phone's platform and its installation do, as the core
//! decides it.

use app_core::kit::Effect;
use app_phone::{PhoneIntent, PhonePage};

use crate::support::{Pocket, on_each_phone};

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
