//! The composer in each state that changes how it is drawn.

use app_world::Step;

use crate::desk::{Desk, PICTURE, Scene, Screens};

/// A composer in each state that changes how it is drawn.
pub const SCENES: &[Scene] = &[write];

fn write(screens: &Screens) {
    let write = |name: &str, desk: &mut Desk| desk.write(screens, name);
    let mut desk = Desk::open("fix-login");
    write("composer.empty", &mut desk);
    desk.type_words("Keep the **old cookie** until the new one is checked.\nThen run `just test`.");
    write("composer.written", &mut desk);

    let mut desk = Desk::open("fix-login");
    desk.type_words("It looks like ");
    desk.pick(1, "login.png", "image/png");
    desk.file_is(1, PICTURE);
    desk.type_words(" and the log says why: ");
    desk.pick(2, "server.log", "text/plain");
    write("composer.files", &mut desk);

    let mut desk = Desk::open("fix-login");
    desk.type_words("/");
    write("composer.commands", &mut desk);
    desk.type_words("rename ");
    desk.pick_of(3, "recording.mov", "video/quicktime", 1 << 40);
    write("composer.refused", &mut desk);

    let mut desk = Desk::open("fix-login");
    desk.say("Why does signing in twice fail?");
    write("composer.working", &mut desk);
    desk.say("And does it fail on the phone too?\n\nIt did last week.");
    desk.say("Check the tests that cover signing in as well.");
    desk.type_words("If so, start with");
    write("composer.queued", &mut desk);
    desk.agent_does(&[Step::Exit { code: 1 }]);
    write("composer.exited", &mut desk);

    let mut desk = Desk::open_from_afar("fix-login");
    desk.type_words("Try it once more");
    let (studio, here) = (desk.studio, desk.here);
    desk.w.cut(studio, here);
    desk.w.advance(60_000);
    write("composer.away", &mut desk);
}
