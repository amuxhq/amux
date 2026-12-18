//! Review comments that go with a message. What waits is told to the chat
//! as a review tells it; here a test does.

use app_core::accounts::Holder;
use app_core::asks::Questions;
use app_core::card::Overview;
use app_core::composer::{Comments, ComposerView, Notice, UnderwayView};
use app_core::kit::{ChatId, Cx, HostFacts, Keyboard, Kind, Offer, Told};
use app_core::new_agent::Manner;
use app_core::{Act, Body, Core, FieldId, News, ReviewChip, RowKind, Shape, Wanted, Why};
use app_desk::{Desk as App, DeskConfig, DeskFrame, DeskIntent, Place};
use app_test::TestApp;
use app_world::{Machine, Step, World};
use ui_format::{AttachmentView, ProsePart};
use ui_state::AgentKey;

/// The desktop app, told what comments wait.
#[derive(Debug)]
enum Commented {}

#[derive(Clone, Debug)]
enum Did {
    Desk(DeskIntent),
    Comments(ChatId, Box<Option<Comments>>),
}

impl From<Act> for Did {
    fn from(act: Act) -> Self {
        Did::Desk(act.into())
    }
}

impl Shape for Commented {
    type Config = DeskConfig;
    type Nav = Place;
    type Intent = Did;
    type Frame = DeskFrame;

    const QUESTIONS: Questions = App::QUESTIONS;
    const OVERVIEW: Overview = App::OVERVIEW;
    const RESTARTS_IN_FRONT: bool = App::RESTARTS_IN_FRONT;

    fn new(config: DeskConfig) -> Place {
        App::new(config)
    }

    fn holder(config: &DeskConfig) -> Holder {
        App::holder(config)
    }

    fn manner(config: &DeskConfig) -> Manner {
        App::manner(config)
    }

    fn go(place: &mut Place, body: &mut Body, did: Did, cx: &mut Cx<'_>) {
        match did {
            Did::Desk(intent) => App::go(place, body, intent, cx),
            Did::Comments(chat, waiting) => {
                body.chats.get_mut(&chat).unwrap().review.waiting = *waiting;
            }
        }
    }

    fn said(place: &mut Place, body: &mut Body, news: News, cx: &mut Cx<'_>) {
        App::said(place, body, news, cx);
    }

    fn settle(place: &mut Place, body: &mut Body, cx: &mut Cx<'_>) -> bool {
        App::settle(place, body, cx)
    }

    fn wanted(place: &Place, body: &Body, facts: &HostFacts) -> Wanted {
        App::wanted(place, body, facts)
    }

    fn frame(place: &Place, body: &Body, told: &Told, keys: &Keyboard) -> DeskFrame {
        App::frame(place, body, told, keys)
    }
}

/// A chat open with an idle agent, and two comments waiting in its review.
struct Desk {
    w: World,
    studio: Machine,
    agent: AgentKey,
    chat: ChatId,
    app: TestApp<Core<Commented>>,
}

fn with_comments() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let agent = studio.agent("fix-login");
    let chat = studio.chat(&agent);
    let mut app = w.attach::<Core<Commented>>(studio);
    app.press_stale(Did::Desk(DeskIntent::OpenChat(chat.clone())));
    w.settle();
    let mut desk = Desk {
        w,
        studio,
        agent,
        chat,
        app,
    };
    desk.waiting(Some(written("rename this")));
    desk
}

/// Two comments, as the text an agent reads.
fn written(text: &str) -> Comments {
    let text = wire::InlineText {
        name: "review".to_owned(),
        text: text.to_owned(),
    };
    Comments {
        chip: ReviewChip {
            comments: 2,
            moved: false,
        },
        attachment: Some(wire::Attachment {
            of: Some(wire::attachment::Of::Text(text)),
            review: Some(wire::SentReview {
                review_id: vec![1],
                round: 1,
                ..Default::default()
            }),
            ..Default::default()
        }),
    }
}

impl Desk {
    /// The review says this waits.
    fn waiting(&mut self, comments: Option<Comments>) {
        self.app
            .press_stale(Did::Comments(self.chat.clone(), Box::new(comments)));
        self.w.settle();
    }

    fn composer(&self) -> &ComposerView {
        &self.app.screen().chats[&self.chat].composer
    }

    /// How many comments the composer says will go.
    fn shown(&self) -> Option<u32> {
        self.composer().comments.as_ref().map(|chip| chip.comments)
    }

    fn type_words(&mut self, text: &str) {
        self.app
            .type_into(&FieldId::Message(self.chat.clone()), text);
    }

    fn words(&self) -> String {
        self.app.written(&FieldId::Message(self.chat.clone())).text
    }

    fn press_send(&mut self) {
        let send = self.composer().send.clone();
        self.app.press(&send);
    }

    fn say(&mut self, text: &str) {
        self.type_words(text);
        self.press_send();
        self.w.settle();
    }

    fn agent_does(&mut self, steps: &[Step]) {
        self.studio.agent_does(&self.agent, steps);
        self.w.settle();
        if steps
            .iter()
            .any(|step| matches!(step, Step::Exit { code: 0 }))
        {
            self.w.advance(5_000);
        }
    }

    fn heard(&self) -> Vec<String> {
        self.studio.prompts_of(&self.agent)
    }

    /// The messages in the chat, the comments each took in brackets.
    fn read(&self) -> Vec<String> {
        let rows = self.app.screen().chats[&self.chat].rows.iter();
        rows.filter_map(|row| match &row.kind {
            RowKind::Prompt { text, .. } => Some(text.iter().map(part).collect()),
            _ => None,
        })
        .collect()
    }

    fn underway(&self) -> UnderwayView {
        self.composer().underway[0].clone()
    }
}

fn part(part: &ProsePart) -> String {
    match part {
        ProsePart::Text(words) => words.source.clone(),
        ProsePart::Attachment(AttachmentView::SentReview { text, .. }) => format!("[{text}]"),
        ProsePart::Attachment(other) => panic!("{other:?}"),
    }
}

#[test]
fn comments_go_with_the_message_after_its_words() {
    let mut desk = with_comments();
    assert_eq!(desk.shown(), Some(2));
    desk.say("please");
    assert_eq!(desk.read(), ["please[rename this]"]);
    assert_eq!(desk.heard(), ["please\u{fffc}"]);
}

#[test]
fn comments_alone_are_a_message() {
    let mut desk = with_comments();
    desk.press_send();
    desk.w.settle();
    assert_eq!(desk.read(), ["[rename this]"]);
}

#[test]
fn comments_that_went_are_hidden_until_the_review_has_others() {
    let mut desk = with_comments();
    desk.type_words("please");
    desk.press_send();
    assert_eq!(desk.shown(), None, "from the moment it is sent");
    desk.w.settle();
    assert_eq!(desk.shown(), None, "the review has not heard yet");
    assert_eq!(desk.composer().send, Offer::Disabled(Why::NothingWritten));
    desk.waiting(None);
    desk.waiting(Some(written("and this")));
    assert_eq!(desk.shown(), Some(2));
}

#[test]
fn a_message_waits_for_the_comments_to_be_read() {
    let mut desk = with_comments();
    desk.waiting(Some(Comments {
        attachment: None,
        ..written("")
    }));
    desk.type_words("please");
    assert_eq!(desk.composer().send, Offer::Disabled(Why::StillAttaching));
    let send = desk.composer().send_once_attached.clone();
    desk.app.press(&send);
    desk.w.settle();
    assert_eq!(desk.read(), [""; 0]);
    desk.waiting(Some(written("rename this")));
    assert_eq!(desk.read(), ["please[rename this]"]);
}

#[test]
fn an_exited_agent_starts_again_with_the_comments() {
    for words in ["carry on", ""] {
        let mut desk = with_comments();
        desk.agent_does(&[Step::Exit { code: 0 }]);
        desk.say(words);
        assert_eq!(desk.read(), [format!("{words}[rename this]")]);
        assert_eq!(desk.words(), "");
    }
}

#[test]
fn a_command_runs_and_the_comments_go_on_waiting() {
    let mut desk = with_comments();
    desk.say("/rename login-timeout");
    assert_eq!(desk.studio.name_of(&desk.agent), "login-timeout");
    assert_eq!(desk.read(), [""; 0]);
    assert_eq!(desk.shown(), Some(2));
}

#[test]
fn comments_of_a_refused_message_wait_again_and_are_not_in_its_words() {
    let mut desk = with_comments();
    let agent = desk.agent.clone();
    let sent = desk.w.hold_request(&desk.app, Kind::SendInput, &agent);
    desk.type_words("please");
    desk.press_send();
    desk.agent_does(&[Step::Exit { code: 0 }]);
    desk.w.release(sent);
    desk.w.settle();
    assert_eq!(desk.words(), "please");
    assert_eq!(desk.shown(), Some(2));
    let notice = desk.composer().notice.clone();
    assert!(matches!(notice, Some(Notice::NotSent(_))), "{notice:?}");
}

#[test]
fn comments_of_a_message_taken_back_wait_again() {
    let mut desk = with_comments();
    desk.waiting(None);
    desk.say("start");
    desk.waiting(Some(written("rename this")));
    desk.say("please");
    assert_eq!(desk.shown(), None);
    let back = desk.composer().queue[0].withdraw.clone();
    desk.app.press(&back);
    desk.w.settle();
    assert_eq!(desk.words(), "please");
    assert_eq!(desk.shown(), Some(2));
}

#[test]
fn a_message_sent_again_takes_the_comments_as_they_now_read() {
    let mut desk = with_comments();
    let agent = desk.agent.clone();
    let sent = desk.w.hold_request(&desk.app, Kind::SendInput, &agent);
    desk.type_words("please");
    desk.press_send();
    desk.w.until_held(&sent);
    desk.w.lose(sent);
    desk.w.settle();
    assert_eq!(desk.shown(), Some(2), "they may not have gone");
    desk.waiting(Some(written("rename that")));
    let resend = desk.underway().resend;
    desk.app.press(&resend);
    desk.w.settle();
    assert_eq!(desk.read(), ["please[rename that]"]);
    assert_eq!(desk.shown(), None);
}

#[test]
fn comments_that_went_with_something_else_are_not_sent_again() {
    let mut desk = with_comments();
    let agent = desk.agent.clone();
    let sent = desk.w.hold_request(&desk.app, Kind::SendInput, &agent);
    desk.type_words("please");
    desk.press_send();
    desk.w.until_held(&sent);
    desk.w.lose(sent);
    desk.w.settle();
    desk.waiting(None);
    let resend = desk.underway().resend;
    desk.app.press(&resend);
    desk.w.settle();
    assert_eq!(desk.read(), ["please"]);
}
