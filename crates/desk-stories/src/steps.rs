//! One long visit, every hand-over of it in order.

use std::path::Path;

use app_core::Act;
use app_core::feed::FeedAct;
use app_desk::{DeskChanges, DeskIntent, DeskScreen, Shows, ToolsAct};
use app_world::Step;

use crate::desk::{Desk, bytes, handed};

/// A visit in which every kind of change crosses: chats opened and left,
/// rows that come, change and go, and words the core takes back.
pub fn write(to: &Path) {
    let mut desk = Desk::begin("fix-login");
    desk.studio.write("README.md", "# Login\n");
    desk.studio.write("src/login.rs", "fn sign_in() {}\n");
    let other = desk.studio.agent("write-docs");
    let mut seen = Seen::default();
    seen.look(&desk);
    let chat = desk.chat.clone();
    desk.go(DeskIntent::OpenPage(app_core::Page::Fleet));
    seen.look(&desk);
    desk.go(DeskIntent::OpenChat(chat.clone()));
    seen.look(&desk);
    desk.type_words("Why does signing in twice fail?");
    seen.look(&desk);
    let send = desk.app.screen().chats[&chat].composer.send.clone();
    desk.app.press(&send);
    // Once while the message is on its way, and once it is there.
    seen.look(&desk);
    desk.w.settle();
    seen.look(&desk);
    for part in [
        "Because the old cookie ",
        "is still sent.",
        " It is set twice.",
    ] {
        let chunks = vec![part.to_owned()];
        desk.studio
            .agent_does(&desk.agent, &[Step::Text { chunks }]);
        desk.w.settle();
        seen.look(&desk);
    }
    desk.say("And on the phone?");
    seen.look(&desk);
    desk.studio.agent_does(&desk.agent, &[Step::TurnEnd]);
    desk.w.settle();
    seen.look(&desk);
    desk.go(DeskIntent::Tools(
        chat.clone(),
        ToolsAct::Open(Shows::Files),
    ));
    seen.look(&desk);
    for n in 0..40 {
        desk.studio
            .agent_says(&desk.agent, &format!("Step {n} is done."));
        desk.w.settle();
        seen.look(&desk);
    }
    let there = desk.studio.chat(&other);
    desk.go(DeskIntent::OpenChat(there));
    seen.look(&desk);
    desk.go(DeskIntent::OpenPage(app_core::Page::NewAgent));
    seen.look(&desk);
    desk.go(DeskIntent::OpenChat(chat.clone()));
    seen.look(&desk);
    let up = FeedAct::Reading {
        newest: false,
        at: None,
    };
    desk.go(Act::Feed(chat, up));
    seen.look(&desk);
    desk.studio
        .agent_says(&desk.agent, "That was the last of it.");
    desk.w.settle();
    seen.look(&desk);
    desk.studio.delete(&desk.agent);
    desk.w.settle();
    seen.look(&desk);

    let last = seen.screen.as_ref().expect("it was looked at");
    let mut all = (seen.changes.len() as u32).to_be_bytes().to_vec();
    all.extend(bytes(&seen.changes));
    all.extend(bytes(&[handed(None, last)]));
    std::fs::write(to.join("steps"), all).expect("the visit is written");
}

/// What an app's native side was handed, look by look.
#[derive(Default)]
struct Seen {
    screen: Option<DeskScreen>,
    changes: Vec<DeskChanges>,
}

impl Seen {
    fn look(&mut self, desk: &Desk) {
        let now = desk.app.screen();
        self.changes.push(handed(self.screen.as_ref(), now));
        self.screen = Some(now.clone());
    }
}
