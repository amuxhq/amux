//! What the stories share: the devices, the person at the terminal, a
//! phone beside them, and an agent's work.

use app_core::accounts::Holder;
use app_core::devices::{DevicesAct, PairingStage};
use app_core::setup::{SetupPairing, SetupScreen, SetupStepView};
use app_core::{Act, ByteKey, Page, SetupStep};
use app_desk::{DeskConfig, DeskCore, DeskIntent};
use app_term::TermConfig;
use app_test::TestApp;
use app_world::{Machine, Step, Tool, ToolClass, World};
use crossterm::event::KeyCode;
use serde_json::json;
use tui::Theme;

use crate::seen::Seen;

pub const ADA: &str = "ada@example.com";

/// The person at the terminal on `here`.
pub fn term(w: World, here: Machine, theme: Theme) -> Seen {
    Seen::with(w, here, TermConfig::default(), theme)
}

/// amux on a device with nothing on it yet, set up already.
pub fn lonely(theme: Theme) -> Seen {
    let mut w = World::new(1);
    let here = w.machine("studio");
    term(w, here, theme)
}

/// amux run for the first time on a device.
pub fn first_run(theme: Theme) -> Seen {
    let mut w = World::new(1);
    let here = w.machine("studio");
    here.first_run();
    here.sandboxes(|at| at.on = true);
    term(w, here, theme)
}

/// The step setting up is on.
pub fn step(seen: &Seen) -> Option<SetupStepView> {
    let setup = seen.app.screen().pages.setup.as_ref()?;
    setup.step.clone()
}

pub fn at(seen: &Seen) -> Option<SetupStep> {
    step(seen).map(|step| step.step)
}

/// Esc on each step until setting up is on `wanted`.
pub fn walk_to(seen: &mut Seen, wanted: SetupStep) {
    for _ in 0..8 {
        if at(seen) == Some(wanted) {
            return;
        }
        seen.code(KeyCode::Esc);
    }
    panic!("setting up never reached {wanted:?}: {:?}", at(seen));
}

/// Esc on each step until setting up is over.
pub fn walk_home(seen: &mut Seen) {
    for _ in 0..8 {
        if at(seen).is_none() {
            return;
        }
        seen.code(KeyCode::Esc);
    }
}

pub fn pairing(seen: &Seen) -> Option<SetupPairing> {
    match step(seen)?.screen {
        SetupScreen::PairPhone(pairing) => Some(pairing),
        _ => None,
    }
}

/// Presses what the core offers, as a click on it does.
pub fn press(seen: &mut Seen, offer: &app_core::Offer) {
    if let Some(act) = offer.ready() {
        seen.send(act.clone());
    }
}

/// A phone beside the device, which an app on it can pair with.
pub struct Phone {
    pub machine: Machine,
    pub app: TestApp<DeskCore>,
}

/// The device, run for the first time, with a phone on the same network.
/// Either may be signed in already.
pub fn with_phone(
    theme: Theme,
    here_account: Option<&str>,
    phone_account: Option<&str>,
) -> (Seen, Phone) {
    let mut w = World::new(1);
    let here = w.machine("studio");
    here.first_run();
    let pixel = w.phone("Ada's iPhone");
    for (machine, account) in [(here, here_account), (pixel, phone_account)] {
        if let Some(email) = account {
            machine.sign_in(email);
        }
    }
    w.nearby(here, pixel);
    let config = DeskConfig {
        holder: Holder::App,
        ..DeskConfig::default()
    };
    let app = w.attach_with::<DeskCore>(pixel, config);
    let seen = term(w, here, theme);
    let mut phone = Phone {
        machine: pixel,
        app,
    };
    phone.app.press_stale(DeskIntent::OpenPage(Page::Devices));
    (seen, phone)
}

impl Phone {
    pub fn does(&mut self, seen: &mut Seen, act: DevicesAct) {
        let profile = ByteKey(self.machine.profile());
        self.app.press_stale(Act::Devices(profile, act));
        seen.w.settle();
    }

    /// Scans the code on the pairing step; its person has not said yes.
    pub fn scans(&mut self, seen: &mut Seen) {
        let link = pairing(seen).and_then(|pairing| pairing.code);
        let link = link.expect("a code is up");
        self.does(seen, DevicesAct::PairByLink(link));
    }

    /// Scans the code, and its person says yes.
    pub fn pairs(&mut self, seen: &mut Seen) {
        self.scans(seen);
        let devices = self.app.screen().pages.devices.as_ref();
        let stage = devices
            .and_then(|devices| devices.pairing.as_ref())
            .map(|pairing| pairing.stage.clone());
        let Some(PairingStage::Compare { yes, .. }) = stage else {
            panic!("the phone is pairing: {stage:?}");
        };
        self.app.press(&yes);
        seen.w.settle();
        seen.draw();
    }

    /// Asks the device to pair from its list of devices.
    pub fn asks(&mut self, seen: &mut Seen) {
        let devices = self.app.screen().pages.devices.as_ref();
        let row = devices.and_then(|devices| devices.rows.iter().find(|row| row.name == "studio"));
        let pair = row.expect("the studio is listed").pair.clone();
        self.app.press(&pair);
        seen.w.settle();
        seen.draw();
    }
}

/// Text the agent says, as one step.
pub fn text(words: &str) -> Step {
    Step::Text {
        chunks: vec![words.to_owned()],
    }
}

/// A command the agent runs without asking.
pub fn command(command: &str, output: &str) -> Step {
    Step::Tool(Tool {
        name: Some("Bash".to_owned()),
        class: ToolClass::Consequential,
        input: Some(json!({ "command": command, "description": "" })),
        outcome: provider_script::Outcome {
            output: output.to_owned(),
            ms: Some(4_000),
            ..Default::default()
        },
        wait_for: None,
    })
}

/// A file the agent reads.
pub fn read(path: &str) -> Step {
    Step::Tool(Tool {
        name: Some("Read".to_owned()),
        class: ToolClass::Exploration,
        input: Some(json!({ "file_path": path })),
        outcome: provider_script::Outcome {
            output: "fn main() {}\n".to_owned(),
            ..Default::default()
        },
        wait_for: None,
    })
}

/// An edit the agent makes to a file.
pub fn edit(path: &str, old: &str, new: &str) -> Step {
    Step::Tool(Tool {
        name: Some("Edit".to_owned()),
        class: ToolClass::Consequential,
        input: Some(json!({ "file_path": path, "old_string": old, "new_string": new })),
        outcome: provider_script::Outcome::default(),
        wait_for: None,
    })
}
