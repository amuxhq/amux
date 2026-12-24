//! A message being written, in each state that changes what stands at the end
//! of its chat; an answer on its way; and a chat with much before it.

use app_core::composer::ComposerAct;
use app_core::feed::FeedAct;
use app_core::kit::{Hearing, HostNews, Kind, Older};
use app_core::{Act, Offer};
use app_phone::{PhoneIntent, PhonePage};
use app_world::{Step, World};
use wire::claude_ask;

use crate::pocket::{ChatPocket, MINUTE, PHONE, Scene, Screens, running, said};

pub const SCENES: &[Scene] = &[written, dictated, refused, answers, history];

fn written(screens: &Screens) {
    let mut chat = ChatPocket::open("fix-login");
    chat.type_words("Keep the **old cookie** until the new one is checked.\nThen run `just test`.");
    chat.write(screens, "composer.written");

    let mut chat = ChatPocket::open("fix-login");
    chat.type_words("/");
    chat.write(screens, "composer.commands");
    chat.type_words("rename ");
    chat.pick_of(3, "recording.mov", "video/quicktime", 1 << 40);
    chat.write(screens, "composer.refused-file");

    // More over the message than a small phone has room for by its keyboard.
    let mut chat = ChatPocket::open("fix-login");
    chat.say("Why does signing in twice fail?");
    chat.agent_does(&[running()]);
    for more in [
        "Look at the cookies too.",
        "And at signing out.",
        "Then run `just test`.",
    ] {
        chat.say(more);
    }
    chat.type_words("Keep the old cookie:\n- until the new one is checked\n- or an hour\n- or never\n- as you see fit\n- but say which\n/");
    chat.write(screens, "composer.crowded");

    let mut chat = ChatPocket::open("fix-login");
    chat.say("Why does signing in twice fail?");
    chat.agent_does(&[Step::Exit { code: 1 }]);
    chat.write(screens, "composer.after-a-failure");
}

fn dictated(screens: &Screens) {
    let mut chat = ChatPocket::open("fix-login");
    chat.type_words("Sign in twice, ");
    chat.act(ComposerAct::Dictate);
    chat.write(screens, "composer.dictation-starting");
    let hears = |chat: &mut ChatPocket, heard| {
        chat.p.app.host(HostNews::Hearing(heard));
        chat.p.w.settle();
    };
    hears(&mut chat, Hearing::Started);
    hears(&mut chat, Hearing::Heard("and then sign out".to_owned()));
    chat.write(screens, "composer.dictation");
    hears(&mut chat, Hearing::Denied);
    chat.write(screens, "composer.dictation-denied");
}

/// A message the connection dropped under, which may or may not have
/// arrived.
fn refused(screens: &Screens) {
    let mut chat = ChatPocket::open("fix-login");
    chat.type_words("Check the tests that cover signing in as well.");
    let agent = chat.agent.clone();
    let held = chat.p.w.hold_request(&chat.p.app, Kind::SendInput, &agent);
    chat.act(ComposerAct::Send);
    chat.p.w.until_held(&held);
    chat.p.w.lose(held);
    chat.p.w.settle();
    chat.write(screens, "composer.may-not-have-arrived");
}

fn answers(screens: &Screens) {
    let question = |secret| wire::Question {
        header: "Token".to_owned(),
        question: "Which token should the test sign in with?".to_owned(),
        options: ["The one in CI", "A new one"]
            .map(|label| wire::QuestionOption {
                label: label.to_owned(),
                ..Default::default()
            })
            .to_vec(),
        allow_other: true,
        secret,
        ..Default::default()
    };
    let asking = |secret| {
        let mut chat = ChatPocket::open("fix-login");
        chat.say("Why does signing in twice fail?");
        let questions = vec![question(secret)];
        let ask = claude_ask::Body::Question(wire::QuestionAsk { questions });
        chat.studio.agent_asks(&chat.agent, "token", ask);
        chat.p.w.settle();
        chat
    };
    let questions = |chat: &ChatPocket| {
        let asks = chat.p.app.screen().chats[&chat.chat].asks.clone();
        asks.expect("it asks").questions.expect("it is a question")
    };
    let press = |chat: &mut ChatPocket, offer: &Offer| {
        chat.p.app.press(offer);
        chat.p.w.settle();
    };

    let mut chat = asking(true);
    let other = questions(&chat).each[0].something_else.clone();
    press(&mut chat, &other);
    let fields = chat.p.app.screen().fields();
    let field = fields
        .into_iter()
        .find(|(field, _)| matches!(field, app_core::FieldId::Ask(..)));
    let (field, _) = field.expect("another answer has a field");
    chat.p.app.type_into(&field, "s3cret");
    chat.write(screens, "ask.secret");

    // One question of one answer goes with the pick.
    let mut chat = asking(false);
    let pick = questions(&chat).each[0].options[0].pick.clone();
    let agent = chat.agent.clone();
    let held = chat.p.w.hold_request(&chat.p.app, Kind::SendInput, &agent);
    chat.p.app.press(&pick);
    chat.p.w.until_held(&held);
    chat.write(screens, "ask.sending");
    chat.p.w.lose(held);
    chat.p.w.settle();
    chat.write(screens, "ask.may-not-have-arrived");

    let mut chat = asking(false);
    chat.p.w.cut(chat.p.phone, chat.studio);
    chat.p.w.advance(MINUTE);
    let pick = questions(&chat).each[0].options[0].pick.clone();
    press(&mut chat, &pick);
    chat.write(screens, "ask.refused");

    let mut chat = asking(false);
    chat.agent_does(&[Step::Exit { code: 0 }]);
    chat.write(screens, "ask.agent-exited");
}

/// Far more turns than are read at once, some of them long.
fn history(screens: &Screens) {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let phone = w.phone(PHONE);
    let agent = studio.agent("long-story");
    for turn in 1..=60 {
        studio.say(&agent, &format!("Question {turn}: what comes next?"));
        let answer = format!("Answer {turn}. ").repeat(1 + turn % 7 * 6);
        studio.agent_does(&agent, &[said(&answer), Step::TurnEnd]);
        w.settle();
    }
    // Paired only now, the phone keeps no more of it than it needs.
    w.pair(phone, studio);
    let mut chat = ChatPocket::with(w, studio, phone, agent);
    let of = chat.chat.clone();
    chat.go(PhoneIntent::Open(PhonePage::Chat(of.clone())));
    chat.write(screens, "chat.long");
    chat.p.w.cut(chat.p.phone, chat.studio);
    chat.p.w.advance(MINUTE);
    let reading = FeedAct::Reading {
        newest: false,
        at: None,
    };
    chat.go(Act::Feed(of.clone(), reading));
    // The phone keeps the newest of it, and reads those itself.
    let older = |chat: &ChatPocket| chat.p.app.screen().chats[&of].feed.older;
    for _ in 0..50 {
        if older(&chat) != Older::Idle {
            break;
        }
        chat.go(Act::Feed(of.clone(), FeedAct::Older));
    }
    assert_eq!(older(&chat), Older::Unreachable);
    chat.write(screens, "chat.older-unreachable");
}
