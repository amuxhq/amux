//! The New Agent page: starting a Claude agent, with a picture and a file,
//! browsing folders, and large text.

use app_core::kit::{FileBytes, Input};
use app_core::message::{MessageAct, Picked};
use app_core::new_agent::NewAgentAct;
use app_core::{Act, FieldId};
use app_phone::{PhoneConfig, PhoneIntent, PhonePage};
use app_world::World;

use crate::pocket::{
    ADA, HOUR, MAC, MINUTE, PHONE, Pocket, Scene, Screens, finishes, repositories, titled,
};

pub const SCENES: &[Scene] = &[new_agent];

fn new_agent(screens: &Screens) {
    let mut w = World::new(1);
    let phone = w.phone(PHONE);
    let mac = w.machine(MAC);
    let build_box = w.machine("build-box");
    let studio = w.machine("studio");
    phone.sign_in(ADA);
    w.at_account(ADA, |a| a.pays = true);
    w.pair(phone, mac);
    w.pair(phone, build_box);
    w.pair(phone, studio);
    repositories(
        mac,
        &["src/amux", "src/website", "src/skills", "src/dotfiles"],
    );
    repositories(build_box, &["srv/amux", "srv/amuxcloud"]);
    repositories(studio, &["src/amux", "src/film"]);
    for (at, folder) in [
        (mac, "src/amux-a2a"),
        (mac, "Desktop/notes"),
        (build_box, "data/models"),
    ] {
        at.write(&format!("{folder}/notes.md"), "# Notes\n");
        at.used_outside(folder);
    }
    let mut p = Pocket::at(w, phone, PhoneConfig::android());
    p.w.advance(HOUR);
    let fix = titled(build_box, "claude", "srv/amux", "Retry the relay handshake");
    finishes(
        build_box,
        &fix,
        "Retry the relay handshake.",
        "It retries three times now.",
    );
    p.w.advance(HOUR);
    let flaky = titled(mac, "claude", "src/amux", "Fix the flaky relay test");
    finishes(
        mac,
        &flaky,
        "The relay test fails one run in ten. Find out why.",
        "It was a race on reconnect: the second hello could beat the first.",
    );
    p.w.cut(phone, studio);
    p.w.advance(MINUTE);

    p.go(PhoneIntent::Open(PhonePage::NewAgent));
    let page = p
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("New Agent is open");
    let pick_mac = page
        .devices
        .iter()
        .find(|device| device.name == MAC)
        .expect("the Mac is listed")
        .pick
        .clone();
    p.press(&pick_mac);
    let page = p
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("New Agent is open");
    let pick_claude = page
        .agents
        .iter()
        .find(|agent| agent.name == "Claude")
        .expect("Claude is offered")
        .pick
        .clone();
    p.press(&pick_claude);

    let profile = p.profile();
    p.app.type_into(
        &FieldId::NewAgent(profile.clone()),
        "The relay drops the first frame after a reconnect. Find out why.",
    );
    p.app
        .type_into(&FieldId::NewAgentName(profile), "first-frame");
    p.w.settle();

    let page = p
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("New Agent is open");
    let chosen = page
        .agents
        .iter()
        .find(|agent| agent.chosen)
        .expect("an agent is chosen");
    assert!(chosen.name == "Claude" && chosen.settings.is_some());
    let choose = page.choose_folder.clone();
    p.write(screens, "new-agent.claude");
    p.write(screens, "new-agent.large-text");

    let profile = p.profile();
    let picture = |source, name: &str, mime: &str| Picked {
        source,
        name: name.to_owned(),
        mime: mime.to_owned(),
        size: 4096,
    };
    let files = vec![
        picture(1, "first-frame.png", "image/png"),
        picture(2, "trace.log", "text/plain"),
    ];
    let attach = MessageAct::Attach {
        files,
        at: None,
        over: 0,
    };
    p.go(Act::NewAgent(profile.clone(), NewAgentAct::Write(attach)));
    let read = Ok(FileBytes::of(vec![b'a'; 4096]));
    p.app.step(Input::FileRead { source: 2, read });
    p.w.settle();
    let page = p.app.screen().pages.new_agent.as_ref();
    let chips = &page.expect("New Agent is open").chips;
    assert_eq!(chips.len(), 2);
    assert!(chips.iter().any(|chip| chip.attaching));
    p.write(screens, "new-agent.attaching");

    p.press(&choose);
    let page = p
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("New Agent is open");
    assert!(page.folders.is_some(), "the folder chooser is open");
    p.write(screens, "new-agent.browsing");
}
