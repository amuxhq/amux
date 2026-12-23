//! Answering what an agent asks.

use app_core::asks::{AnswerKey, AskField, AsksAct, AsksView, FormEntry};
use app_core::composer::Notice;
use app_core::kit::{Effect, HostNews, KeysTarget, Kind, Offer};
use app_core::{
    Act, AskMode, CardState, ChoiceOutcome, FieldId, FieldProblem, QuestionAnswerSummary, Why,
};
use app_world::{Machine, Step};
use ui_state::{AgentKey, RefusalReason};
use wire::claude_answer::Of as Answer;
use wire::claude_ask::Body as Ask;
use wire::{
    ClaudeGrant, ClaudePermissionAsk, FormAction, FormAsk, LinkAsk, PermissionAllow,
    PermissionDeny, PlanAsk, PlanChoice, Question, QuestionAsk, QuestionOption, QuestionResponse,
    claude_input, permission_answer,
};

use crate::elsewhere::{Phone, on_a_phone};
use crate::support::{Desk, far_away, while_it_works};

/// Long enough for an ask to have been read.
const READ_MS: i64 = 500;
/// Long enough after the last letter for nobody to be writing.
const THOUGHT_MS: i64 = 3_000;

impl Desk {
    pub fn asked(&mut self, key: &str, ask: Ask) {
        self.studio.agent_asks(&self.agent, key, ask);
    }

    fn ask(&self) -> &AsksView {
        self.pane().asks.as_ref().expect("an ask stands")
    }

    fn on_ask(&mut self, act: AsksAct) {
        self.app.press_stale(Act::Asks(self.chat.clone(), act));
        self.w.settle();
    }

    fn answer(&mut self, offer: impl Fn(&AsksView) -> Offer<Act, Why>) {
        let offer = offer(self.ask());
        self.press(&offer);
    }

    fn answers(&self) -> Vec<Answer> {
        answers_to(self.studio, &self.agent)
    }

    fn ask_field(&self, field: AskField) -> FieldId {
        FieldId::Ask(self.chat.clone(), self.ask().card.key.clone(), field)
    }

    pub fn write_in(&mut self, field: AskField, words: &str) {
        let field = self.ask_field(field);
        self.app.type_into(&field, words);
    }

    fn entered(&self, field: AskField) -> String {
        self.app.written(&self.ask_field(field)).text
    }

    fn choose(&mut self, question: usize, option: usize) {
        self.answer(|ask| picks(ask, question, option));
    }

    fn picked(&self, question: usize) -> Vec<bool> {
        let questions = self.ask().questions.as_ref().expect("it is a question");
        let options = &questions.each[question].options;
        options.iter().map(|option| option.picked).collect()
    }
}

fn answers_to(studio: Machine, agent: &AgentKey) -> Vec<Answer> {
    let asked = studio.asked_of(agent).into_iter();
    asked
        .filter_map(|of| match of {
            claude_input::Of::Answer(answer) => answer.of,
            _ => None,
        })
        .collect()
}

fn picks(ask: &AsksView, question: usize, option: usize) -> Offer<Act, Why> {
    let questions = ask.questions.as_ref().expect("it is a question");
    questions.each[question].options[option].pick.clone()
}

fn main(ask: &AsksView) -> Offer<Act, Why> {
    ask.main
        .as_ref()
        .expect("an answer is expected")
        .press
        .clone()
}

fn refusal(ask: &AsksView) -> Offer<Act, Why> {
    ask.refusals
        .first()
        .expect("it may be refused")
        .press
        .clone()
}

fn send(ask: &AsksView) -> Offer<Act, Why> {
    ask.questions
        .as_ref()
        .expect("it is a question")
        .send
        .clone()
}

fn note_send(ask: &AsksView) -> Offer<Act, Why> {
    ask.note
        .as_ref()
        .expect("it is being refused")
        .send
        .press
        .clone()
}

fn to_run(command: &str) -> Ask {
    Ask::Permission(ClaudePermissionAsk {
        tool_name: "Bash".to_owned(),
        description: command.to_owned(),
        ..Default::default()
    })
}

fn question(text: &str, options: &[&str]) -> Question {
    let options = options.iter().map(|label| QuestionOption {
        label: (*label).to_owned(),
        ..Default::default()
    });
    Question {
        question: text.to_owned(),
        options: options.collect(),
        allow_other: true,
        ..Default::default()
    }
}

fn questions(questions: Vec<Question>) -> Ask {
    Ask::Question(QuestionAsk { questions })
}

pub fn three_questions() -> Ask {
    questions(vec![
        question("Which?", &["red", "blue"]),
        question("How many?", &["one", "two"]),
        question("When?", &["now", "later"]),
    ])
}

fn plan() -> Ask {
    Ask::Plan(PlanAsk {
        choices: vec![
            PlanChoice::Start as i32,
            PlanChoice::StartSwitching as i32,
            PlanChoice::KeepPlanning as i32,
        ],
        switch_permission: "auto".to_owned(),
    })
}

fn picked(option: u32) -> QuestionResponse {
    QuestionResponse {
        selected: vec![option],
        ..Default::default()
    }
}

fn allowed(scope: Option<u32>) -> Answer {
    Answer::Permission(wire::PermissionAnswer {
        of: Some(permission_answer::Of::Allow(PermissionAllow { scope })),
    })
}

fn denied(note: &str) -> Answer {
    Answer::Permission(wire::PermissionAnswer {
        of: Some(permission_answer::Of::Deny(PermissionDeny {
            note: note.to_owned(),
            stop: false,
        })),
    })
}

fn responses(answers: Vec<QuestionResponse>) -> Answer {
    Answer::Question(wire::QuestionAnswer { answers })
}

// --- which ask, and when ------------------------------------------------------------

#[test]
fn a_half_written_message_waits_behind_an_ask_and_comes_back_after() {
    let mut desk = while_it_works();
    desk.type_words("and then the tests");
    desk.asked("one", to_run("ls"));
    desk.answer(main);
    assert_eq!(desk.answers(), [allowed(None)]);
    assert_eq!(desk.pane().asks, None);
    assert_eq!(desk.written(), "and then the tests");
}

#[test]
fn a_return_meant_for_a_message_does_not_answer_an_ask_that_just_appeared() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("rm -r build"));
    assert!(!desk.ask().takes_keys);
    assert_eq!(desk.ask().by_return, Offer::Hidden);
    assert_eq!(desk.ask().by_escape, Offer::Hidden);
    let ask = desk.ask().card.key.clone();
    for key in [AnswerKey::Return, AnswerKey::Escape] {
        desk.on_ask(AsksAct::Key {
            ask: ask.clone(),
            key,
        });
    }
    assert_eq!(desk.answers(), []);
    // Somebody still typing has not looked up yet.
    desk.w.advance(READ_MS - 1);
    desk.on_ask(AsksAct::KeyPressed);
    desk.w.advance(READ_MS - 1);
    assert!(!desk.ask().takes_keys);
    desk.w.advance(1);
    assert!(desk.ask().takes_keys);
    desk.answer(|ask| ask.by_return.clone());
    assert_eq!(desk.answers(), [allowed(None)]);
}

#[test]
fn an_ask_that_takes_keys_goes_on_taking_them() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    desk.w.advance(READ_MS);
    desk.on_ask(AsksAct::KeyPressed);
    assert!(desk.ask().takes_keys);
}

#[test]
fn words_meant_for_the_message_go_into_it_and_answer_nothing_however_long_the_pause() {
    let mut desk = while_it_works();
    desk.type_words("and then");
    desk.asked("one", to_run("rm -r build"));
    // They look at the keyboard, and think.
    desk.w.advance(60_000);
    let message = KeysTarget::Field(desk.field());
    assert_eq!(desk.app.keys(), Some(message), "the keys are still its own");
    assert!(!desk.ask().takes_keys);
    assert_eq!(desk.pane().composer.keys.escape, Offer::Hidden);
    desk.type_words(" the tests");
    assert_eq!(desk.written(), "and then the tests");
    let enter = desk.pane().composer.keys.enter.clone();
    desk.press(&enter);
    assert_eq!(desk.answers(), []);
    assert_eq!(desk.written(), "", "the Return that ended it sent it");
    assert!(desk.pane().asks.is_some());
}

#[test]
fn a_pause_with_nothing_written_yet_is_no_answer_either() {
    let mut desk = while_it_works();
    desk.type_words("x");
    desk.app.write_over(&desk.field(), "");
    desk.asked("one", to_run("rm -r build"));
    desk.w.advance(THOUGHT_MS - 1);
    assert!(!desk.ask().takes_keys);
    desk.w.advance(READ_MS);
    assert!(desk.ask().takes_keys);
    // A letter later the keys are the message's again.
    desk.type_words("x");
    assert!(!desk.ask().takes_keys);
}

#[test]
fn return_in_an_empty_message_answers_once_the_ask_was_there_to_read() {
    let mut desk = while_it_works();
    desk.w.advance(THOUGHT_MS);
    desk.asked("one", to_run("ls"));
    let keys = |desk: &Desk| desk.pane().composer.keys.clone();
    assert_eq!(keys(&desk).enter, Offer::Disabled(Why::NothingWritten));
    desk.w.advance(READ_MS);
    assert_eq!(keys(&desk).enter, desk.ask().by_return);
    assert_eq!(keys(&desk).escape, desk.ask().by_escape);
    desk.press(&keys(&desk).enter);
    assert_eq!(desk.answers(), [allowed(None)]);
}

#[test]
fn whoever_turns_to_the_ask_by_tab_answers_it_and_keeps_the_words() {
    let mut desk = while_it_works();
    desk.type_words("and then");
    desk.asked("one", to_run("ls"));
    let tab = desk.pane().composer.keys.tab.clone();
    desk.press(&tab);
    assert_eq!(desk.app.keys(), Some(KeysTarget::Ask(desk.chat.clone())));
    assert!(desk.ask().takes_keys);
    // Back in the message its keys are its own.
    let message = KeysTarget::Field(desk.field());
    desk.app.click_into(Some(message.clone()));
    assert!(!desk.ask().takes_keys);
    desk.app
        .click_into(Some(KeysTarget::Ask(desk.chat.clone())));
    desk.answer(|ask| ask.by_return.clone());
    assert_eq!(desk.answers(), [allowed(None)]);
    assert_eq!(desk.app.keys(), Some(message));
    assert_eq!(desk.written(), "and then");
}

#[test]
fn the_arrows_go_through_a_questions_answers_and_return_sends_the_one_shown() {
    let mut desk = while_it_works();
    let colours = question("Which?", &["dark blue", "green", "red"]);
    desk.asked("one", questions(vec![colours]));
    let down = desk.pane().composer.keys.down.clone();
    desk.press(&down);
    assert_eq!(desk.picked(0), [true, false, false]);
    assert_eq!(desk.app.keys(), Some(KeysTarget::Ask(desk.chat.clone())));
    let ask = desk.ask().card.key.clone();
    let arrow = |back| AsksAct::Arrow {
        ask: ask.clone(),
        question: None,
        back,
    };
    desk.on_ask(arrow(false));
    desk.on_ask(arrow(false));
    assert_eq!(desk.picked(0), [false, false, true]);
    desk.on_ask(arrow(false));
    assert_eq!(desk.picked(0), [true, false, false], "round to the first");
    desk.on_ask(arrow(true));
    desk.answer(|ask| ask.by_return.clone());
    assert_eq!(desk.answers(), [responses(vec![picked(2)])]);
}

#[test]
fn a_click_answers_an_ask_that_just_appeared() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    desk.answer(main);
    assert_eq!(desk.answers(), [allowed(None)]);
}

#[test]
fn the_key_for_one_ask_does_not_answer_the_next() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    desk.asked("two", to_run("rm -r build"));
    desk.w.advance(READ_MS);
    let by_return = desk.ask().by_return.clone();
    desk.app.press(&by_return);
    desk.app.press(&by_return);
    desk.w.settle();
    assert_eq!(desk.ask().card.key, "two");
    assert!(!desk.ask().takes_keys);
    assert_eq!(desk.answers().len(), 1);
}

#[test]
fn an_ask_come_back_to_waits_again_before_it_takes_keys() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    desk.w.advance(READ_MS);
    let chat = desk.chat.clone();
    desk.leave();
    desk.open(&chat);
    assert!(!desk.ask().takes_keys);
    desk.w.advance(READ_MS);
    assert!(desk.ask().takes_keys);
}

#[test]
fn the_next_ask_shows_by_itself_with_nothing_of_the_first() {
    let mut desk = while_it_works();
    desk.asked("one", questions(vec![question("Which?", &["red", "blue"])]));
    desk.asked(
        "two",
        questions(vec![question("How?", &["slowly", "fast"])]),
    );
    assert_eq!((desk.ask().card.position, desk.ask().card.count), (1, 2));
    assert_eq!(desk.ask().card.key, "one");
    desk.choose(0, 1);
    desk.answer(|ask| ask.questions.as_ref().unwrap().each[0].add_note.clone());
    desk.write_in(AskField::QuestionNote(0), "not dark");
    desk.answer(send);
    assert_eq!((desk.ask().card.position, desk.ask().card.count), (1, 1));
    assert_eq!(desk.ask().card.key, "two");
    assert_eq!(desk.picked(0), [false, false]);
    assert_eq!(desk.ask().questions.as_ref().unwrap().each[0].note, None);
}

#[test]
fn an_answer_goes_to_the_ask_it_was_pressed_on_or_nowhere() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    desk.asked("two", to_run("rm -r build"));
    let allow = main(desk.ask());
    desk.studio.agent_stops_asking(&desk.agent, "one");
    desk.app
        .press_stale(allow.ready().expect("it was there").clone());
    desk.w.settle();
    assert_eq!(desk.answers(), []);
    assert_eq!(desk.ask().card.key, "two");
}

#[test]
fn an_ask_answered_in_another_window_goes_with_the_half_answer_to_it() {
    let mut desk = while_it_works();
    let colours = || questions(vec![question("Which?", &["red", "blue"])]);
    desk.asked("one", colours());
    desk.choose(0, 0);
    desk.write_in(AskField::Other(0), "green");
    let mut other = desk.another();
    let theirs = other.screen().chats[&desk.chat].asks.clone().unwrap();
    other.press(&picks(&theirs, 0, 1));
    let theirs = other.screen().chats[&desk.chat].asks.clone().unwrap();
    other.press(&send(&theirs));
    desk.w.settle();
    assert_eq!(desk.answers(), [responses(vec![picked(1)])]);
    assert_eq!(desk.pane().asks, None);
    desk.asked("two", colours());
    assert_eq!(desk.picked(0), [false, false]);
    assert_eq!(desk.entered(AskField::Other(0)), "");
}

#[test]
fn an_answer_to_an_ask_that_had_just_closed_is_turned_away_and_says_so() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    let sent = desk.hold_request(Kind::SendInput);
    let allow = main(desk.ask());
    desk.app.press(&allow);
    desk.w.until_held(&sent);
    desk.studio.agent_stops_asking(&desk.agent, "one");
    desk.w.release(sent);
    desk.w.settle();
    assert_eq!(desk.answers(), []);
    assert_eq!(desk.pane().asks, None);
    let Some(Notice::NotSent(why)) = &desk.composer().notice else {
        panic!("it says nothing: {:?}", desk.composer().notice);
    };
    assert_eq!(why.reason, RefusalReason::ClosedAsk);
}

#[test]
fn an_ask_answered_while_this_device_was_away_is_gone_once_it_is_back() {
    let mut desk = far_away();
    desk.say("start");
    desk.asked("one", to_run("ls"));
    let (studio, here) = (desk.studio, desk.here);
    desk.w.cut(studio, here);
    desk.studio.agent_stops_asking(&desk.agent, "one");
    desk.w.advance(60_000);
    desk.w.mend(studio, here);
    desk.w.advance(60_000);
    assert_eq!(desk.pane().asks, None);
}

#[test]
fn what_a_subagent_asks_is_answered_in_its_own_chat() {
    let mut desk = while_it_works();
    let inside = desk.studio.starts_inside(&desk.agent, "look-around");
    desk.studio.asks_inside(&desk.agent, "look-around", "one");
    assert_eq!(desk.pane().asks, None);
    let chat = desk.studio.chat(&inside);
    desk.open(&chat);
    let ask = desk.app.screen().chats[&chat].asks.clone();
    desk.app.press(&main(&ask.expect("it asks there")));
    desk.w.settle();
    assert_eq!(desk.app.screen().chats[&chat].asks, None);
}

// --- answering ------------------------------------------------------------------------

#[test]
fn what_is_always_allowed_is_what_was_offered() {
    let mut desk = while_it_works();
    let grant = |rule: &str| ClaudeGrant {
        rules: vec![rule.to_owned()],
        ..Default::default()
    };
    desk.asked(
        "one",
        Ask::Permission(ClaudePermissionAsk {
            tool_name: "Bash".to_owned(),
            scopes: vec![grant("Bash(ls)"), grant("Bash(cargo test)")],
            ..Default::default()
        }),
    );
    assert_eq!(
        desk.ask().main.as_ref().unwrap().outcome,
        ChoiceOutcome::AllowOnce
    );
    desk.answer(|ask| ask.others[1].press.clone());
    assert_eq!(desk.answers(), [allowed(Some(1))]);
}

#[test]
fn no_key_allows_an_ask_that_is_to_be_refused_unless_told_otherwise() {
    let mut desk = while_it_works();
    desk.asked(
        "one",
        Ask::Permission(ClaudePermissionAsk {
            tool_name: "Bash".to_owned(),
            default_to_no: true,
            ..Default::default()
        }),
    );
    desk.w.advance(READ_MS);
    assert!(desk.ask().main.is_none());
    assert_eq!(desk.ask().by_return, Offer::Hidden);
    desk.on_ask(AsksAct::Key {
        ask: "one".to_owned(),
        key: AnswerKey::Return,
    });
    assert_eq!(desk.answers(), []);
    desk.answer(|ask| ask.others[0].press.clone());
    assert_eq!(desk.answers(), [allowed(None)]);
}

#[test]
fn a_refusal_takes_a_reason_that_may_be_left_out() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    desk.w.advance(READ_MS);
    desk.answer(|ask| ask.by_escape.clone());
    assert_eq!(desk.ask().mode, AskMode::DenyNote);
    desk.answer(|ask| ask.by_escape.clone());
    assert_eq!(desk.ask().mode, AskMode::Normal);
    assert_eq!(desk.answers(), []);
    desk.answer(refusal);
    desk.answer(note_send);
    desk.asked("two", to_run("ls"));
    desk.answer(refusal);
    desk.write_in(AskField::Note, " use the other folder ");
    desk.answer(note_send);
    assert_eq!(desk.answers(), [denied(""), denied("use the other folder")]);
}

#[test]
fn the_note_goes_with_the_refusal_that_was_pressed() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    desk.answer(|ask| ask.refusals[1].press.clone());
    let note = desk.ask().note.as_ref().unwrap();
    assert_eq!(note.send.outcome, ChoiceOutcome::DenyAndStop);
    assert_eq!(note.others[0].outcome, ChoiceOutcome::Deny);
    desk.answer(|ask| ask.back.clone());
    desk.answer(|ask| ask.refuse.clone());
    let note = desk.ask().note.as_ref().unwrap();
    assert_eq!(note.send.outcome, ChoiceOutcome::Deny);
}

#[test]
fn a_plan_goes_back_only_with_what_to_change() {
    let mut desk = while_it_works();
    desk.asked("one", plan());
    desk.answer(refusal);
    assert_eq!(note_send(desk.ask()), Offer::Disabled(Why::NothingWritten));
    desk.write_in(AskField::Note, "  ");
    assert_eq!(note_send(desk.ask()), Offer::Disabled(Why::NothingWritten));
    desk.write_in(AskField::Note, "smaller steps");
    desk.answer(note_send);
    let sent = Answer::Plan(wire::PlanAnswer {
        choice: PlanChoice::KeepPlanning as i32,
        note: Some("smaller steps".to_owned()),
    });
    assert_eq!(desk.answers(), [sent]);
}

#[test]
fn an_approved_plan_changes_the_permission_only_if_the_person_says() {
    let mut desk = while_it_works();
    let approved = |choice: PlanChoice| {
        Answer::Plan(wire::PlanAnswer {
            choice: choice as i32,
            note: None,
        })
    };
    desk.asked("one", plan());
    let switch = desk.ask().switch.clone().expect("it may change");
    assert!(!switch.on);
    assert!(
        matches!(&switch.with, ChoiceOutcome::ApprovePlan { mode, .. } if mode == "auto"),
        "it names the new permission"
    );
    desk.answer(main);
    desk.asked("two", plan());
    desk.answer(|ask| ask.switch.as_ref().unwrap().turn.clone());
    desk.answer(main);
    assert_eq!(
        desk.answers(),
        [
            approved(PlanChoice::Start),
            approved(PlanChoice::StartSwitching)
        ]
    );
}

#[test]
fn several_options_go_with_the_persons_own_words() {
    let mut desk = while_it_works();
    let many = Question {
        multi_select: true,
        ..question("Which?", &["red", "blue", "green"])
    };
    desk.asked("one", questions(vec![many]));
    desk.choose(0, 0);
    desk.choose(0, 1);
    desk.choose(0, 2);
    desk.choose(0, 1);
    desk.write_in(AskField::Other(0), "mauve");
    assert_eq!(desk.picked(0), [true, false, true]);
    desk.answer(send);
    let sent = QuestionResponse {
        selected: vec![0, 2],
        other: Some("mauve".to_owned()),
        note: None,
    };
    assert_eq!(desk.answers(), [responses(vec![sent])]);
}

#[test]
fn the_persons_own_answer_takes_the_place_of_a_pick_and_the_other_way_round() {
    let mut desk = while_it_works();
    desk.asked("one", questions(vec![question("Which?", &["red", "blue"])]));
    desk.choose(0, 0);
    desk.write_in(AskField::Other(0), "mauve");
    assert_eq!(desk.picked(0), [false, false]);
    desk.choose(0, 1);
    assert_eq!(desk.entered(AskField::Other(0)), "");
    desk.write_in(AskField::Other(0), " ");
    assert_eq!(send(desk.ask()), Offer::Disabled(Why::NothingAnswered));
}

#[test]
fn the_options_the_agent_recommends_are_picked_on_a_card_of_them_all() {
    let mut desk = while_it_works();
    let mut asked = question("Which?", &["red", "blue"]);
    asked.options[1].recommended = true;
    desk.asked(
        "one",
        questions(vec![asked, question("When?", &["now", "later"])]),
    );
    assert_eq!(desk.picked(0), [false, true]);
    assert_eq!(desk.picked(1), [false, false]);
    // Picking only picks.
    desk.choose(0, 0);
    assert_eq!(desk.answers(), []);
    desk.answer(send);
    let skipped = QuestionResponse::default();
    assert_eq!(desk.answers(), [responses(vec![picked(0), skipped])]);
}

#[test]
fn skipping_one_question_keeps_the_answers_to_the_others() {
    let mut desk = while_it_works();
    desk.asked("one", three_questions());
    let skip_all = |ask: &AsksView| ask.questions.as_ref().unwrap().skip_all.clone();
    assert!(matches!(skip_all(desk.ask()), Offer::Ready(_)));
    let stale = skip_all(desk.ask());
    desk.choose(0, 1);
    assert_eq!(skip_all(desk.ask()), Offer::Hidden);
    desk.app.press_stale(stale.ready().unwrap().clone());
    desk.answer(|ask| ask.questions.as_ref().unwrap().each[1].skip.clone());
    desk.answer(send);
    let skipped = QuestionResponse::default();
    let sent = vec![picked(1), skipped.clone(), skipped];
    assert_eq!(desk.answers(), [responses(sent)]);
}

#[test]
fn every_question_can_be_skipped_while_none_is_answered() {
    let mut desk = while_it_works();
    desk.asked("one", three_questions());
    desk.answer(|ask| ask.questions.as_ref().unwrap().skip_all.clone());
    let skipped = vec![QuestionResponse::default(); 3];
    assert_eq!(desk.answers(), [responses(skipped)]);
}

#[test]
fn a_note_goes_with_the_answer_to_its_question() {
    let mut desk = while_it_works();
    desk.asked("one", three_questions());
    desk.choose(1, 0);
    desk.answer(|ask| ask.questions.as_ref().unwrap().each[1].add_note.clone());
    desk.write_in(AskField::QuestionNote(1), "for now");
    desk.answer(send);
    let noted = QuestionResponse {
        note: Some("for now".to_owned()),
        ..picked(0)
    };
    let skipped = QuestionResponse::default();
    let sent = vec![skipped.clone(), noted, skipped];
    assert_eq!(desk.answers(), [responses(sent)]);
}

#[test]
fn words_in_place_of_an_answer_go_with_what_was_answered_so_far() {
    let mut desk = while_it_works();
    desk.asked("one", three_questions());
    desk.choose(0, 1);
    desk.answer(|ask| ask.reply.clone());
    let reply = |ask: &AsksView| ask.replying.as_ref().unwrap().send.clone();
    assert_eq!(reply(desk.ask()), Offer::Disabled(Why::NothingWritten));
    desk.write_in(AskField::Reply, "what do you mean?");
    desk.answer(reply);
    let [Answer::Reply(sent)] = &desk.answers()[..] else {
        panic!("one reply was sent: {:?}", desk.answers());
    };
    assert_eq!(sent.text, "what do you mean?");
    assert_eq!(sent.answers_so_far[0], picked(1));
}

#[test]
fn a_secret_answer_is_shown_nowhere() {
    let mut desk = while_it_works();
    let secret = Question {
        secret: true,
        ..question("The key?", &[])
    };
    desk.asked("one", questions(vec![secret]));
    desk.write_in(AskField::Other(0), "hunter2");
    let each = &desk.ask().questions.as_ref().unwrap().each;
    assert_eq!(each[0].summary, QuestionAnswerSummary::SecretAnswered);
    desk.answer(send);
    let sent = QuestionResponse {
        other: Some("hunter2".to_owned()),
        ..Default::default()
    };
    assert_eq!(desk.answers(), [responses(vec![sent])]);
    assert!(!format!("{:?}", desk.app.screen()).contains("hunter2"));
}

const SCHEMA: &str = r#"{"type":"object","required":["name"],"properties":{
    "name":{"type":"string","minLength":3},
    "copies":{"type":"integer","default":2,"maximum":5},
    "loud":{"type":"boolean","default":true},
    "size":{"enum":["small","large"]}}}"#;

fn form() -> Ask {
    Ask::Form(FormAsk {
        server: "printer".to_owned(),
        message: "How?".to_owned(),
        schema_json: SCHEMA.as_bytes().to_vec(),
    })
}

#[test]
fn a_form_starts_with_its_defaults_and_goes_only_once_it_is_right() {
    let mut desk = while_it_works();
    desk.asked("one", form());
    let problems = |desk: &Desk| -> Vec<Option<FieldProblem>> {
        let fields = desk.ask().form.iter();
        fields.map(|field| field.problem.clone()).collect()
    };
    assert_eq!(desk.entered(AskField::Form(1)), "2");
    assert!(matches!(
        desk.ask().form[2].entry,
        FormEntry::Toggle { on: true, .. }
    ));
    assert_eq!(main(desk.ask()), Offer::Disabled(Why::NotFilledIn));
    assert_eq!(problems(&desk), [None, None, None, None]);
    desk.write_in(AskField::Form(0), "ab");
    desk.write_in(AskField::Form(1), "0");
    let short = FieldProblem::TooShort { min_length: 3 };
    let many = FieldProblem::AboveMaximum { maximum: 5.0 };
    assert_eq!(problems(&desk), [Some(short), Some(many), None, None]);
    assert_eq!(main(desk.ask()), Offer::Disabled(Why::NotFilledIn));
    let copies = desk.ask_field(AskField::Form(1));
    desk.app.write_over(&copies, "3");
    desk.write_in(AskField::Form(0), "c");
    desk.answer(|ask| match &ask.form[3].entry {
        FormEntry::OneOf { options, .. } => options[1].pick.clone(),
        other => panic!("it is one of two: {other:?}"),
    });
    desk.answer(main);
    let [Answer::Form(sent)] = &desk.answers()[..] else {
        panic!("one form was sent: {:?}", desk.answers());
    };
    let content = String::from_utf8(sent.content_json.clone()).unwrap();
    for part in [
        r#""name":"abc""#,
        r#""copies":3"#,
        r#""loud":true"#,
        r#""size":"large""#,
    ] {
        assert!(content.contains(part), "{part} is in {content}");
    }
}

#[test]
fn a_form_can_be_declined_unfilled() {
    let mut desk = while_it_works();
    desk.asked("one", form());
    desk.answer(refusal);
    let [Answer::Form(sent)] = &desk.answers()[..] else {
        panic!("it was declined: {:?}", desk.answers());
    };
    assert_eq!(sent.action(), FormAction::Decline);
}

fn link(url: &str) -> Ask {
    Ask::Link(LinkAsk {
        server: "tickets".to_owned(),
        message: "Sign in".to_owned(),
        url: url.to_owned(),
    })
}

#[test]
fn a_page_on_the_agents_own_device_opens_only_there() {
    let local = "http://localhost:4000/in";
    let mut desk = far_away();
    desk.say("start");
    desk.asked("one", link(local));
    let shown = desk.ask().link.clone().unwrap();
    assert_eq!(shown.only_on.as_deref(), Some("studio"));
    assert_eq!(shown.open, Offer::Hidden);
    let mut desk = while_it_works();
    desk.asked("one", link(local));
    assert_eq!(desk.ask().link.as_ref().unwrap().only_on, None);
    desk.app.effects();
    desk.answer(|ask| ask.link.as_ref().unwrap().open.clone());
    assert_eq!(desk.app.effects(), [Effect::OpenUrl(local.to_owned())]);
    assert!(desk.ask().link.as_ref().unwrap().opened);
    desk.answer(main);
    assert_eq!(desk.answers().len(), 1);
}

#[test]
fn an_ask_this_version_cannot_read_can_only_be_stopped() {
    let mut desk = while_it_works();
    desk.studio.agent_asks_the_unknown(&desk.agent, "one");
    desk.w.advance(READ_MS);
    let ask = desk.ask();
    assert!(ask.main.is_none() && ask.others.is_empty() && ask.refusals.is_empty());
    assert_eq!(
        (&ask.by_return, &ask.by_escape),
        (&Offer::Hidden, &Offer::Hidden)
    );
    assert_eq!(ask.reply, Offer::Hidden);
    assert!(matches!(desk.composer().stop, Offer::Ready(_)));
}

#[test]
fn the_turn_can_be_stopped_while_an_ask_waits_and_the_agent_stays() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    let stop = desk.composer().stop.clone();
    desk.app.press(&stop);
    desk.w.settle();
    assert_eq!(desk.pane().asks, None);
    assert_eq!(desk.answers(), []);
    desk.say("something else");
    assert_eq!(desk.heard(), ["start", "something else"]);
}

// --- after answering ----------------------------------------------------------------

#[test]
fn nothing_more_can_be_pressed_while_an_answer_is_on_its_way() {
    let mut desk = while_it_works();
    desk.asked("one", three_questions());
    desk.choose(0, 0);
    let held = desk.hold_request(Kind::SendInput);
    let before = desk.ask().clone();
    let press = send(&before);
    desk.app.press(&press);
    desk.w.until_held(&held);
    assert_eq!(desk.ask().card.state, CardState::Sending);
    assert_eq!(send(desk.ask()), Offer::Disabled(Why::Working));
    assert_eq!(desk.ask().reply, Offer::Disabled(Why::Working));
    for stale in [
        send(&before),
        before.questions.unwrap().skip_all,
        before.reply,
    ] {
        if let Some(act) = stale.ready() {
            desk.app.press_stale(act.clone());
        }
    }
    desk.w.release(held);
    desk.w.settle();
    assert_eq!(desk.answers().len(), 1);
}

#[test]
fn an_answer_refused_because_its_device_is_away_is_not_sent_later() {
    let mut desk = far_away();
    desk.say("start");
    desk.asked("one", three_questions());
    let (studio, here) = (desk.studio, desk.here);
    desk.w.cut(studio, here);
    desk.w.advance(60_000);
    desk.choose(0, 1);
    desk.write_in(AskField::Other(1), "about a dozen");
    desk.answer(send);
    let CardState::Rejected(why) = &desk.ask().card.state else {
        panic!("it was refused: {:?}", desk.ask().card.state);
    };
    assert_eq!(why.reason, RefusalReason::HostUnreachable);
    assert_eq!(desk.picked(0), [false, true]);
    assert_eq!(desk.entered(AskField::Other(1)), "about a dozen");
    desk.w.mend(studio, here);
    desk.w.advance(60_000);
    assert_eq!(desk.answers(), []);
    desk.answer(send);
    assert_eq!(desk.answers().len(), 1);
    assert_eq!(desk.pane().asks, None);
}

/// An answer the agent's device never had, with nobody here to know.
fn unconfirmed() -> Desk {
    let mut desk = far_away();
    desk.say("start");
    desk.asked("one", three_questions());
    desk.choose(0, 1);
    let held = desk.hold_request(Kind::SendInput);
    let press = send(desk.ask());
    desk.app.press(&press);
    desk.w.until_held(&held);
    desk.w.lose(held);
    desk.w.settle();
    assert_eq!(desk.ask().card.state, CardState::NotConfirmed);
    desk
}

#[test]
fn an_answer_that_may_not_have_arrived_is_sent_again_only_by_the_person() {
    let mut desk = unconfirmed();
    assert_eq!(send(desk.ask()), Offer::Disabled(Why::NotConfirmed));
    desk.w.advance(600_000);
    assert_eq!(desk.answers(), []);
    let resend = desk.ask().resend.clone();
    let held = desk.hold_request(Kind::SendInput);
    desk.app.press(&resend);
    desk.w.until_held(&held);
    desk.app.press(&resend);
    desk.w.release(held);
    desk.w.settle();
    let skipped = QuestionResponse::default();
    let sent = vec![picked(1), skipped.clone(), skipped];
    assert_eq!(desk.answers(), [responses(sent)]);
    assert_eq!(desk.pane().asks, None);
}

#[test]
fn an_answer_put_aside_leaves_the_ask_open_with_what_was_entered() {
    let mut desk = unconfirmed();
    desk.answer(|ask| ask.discard.clone());
    assert_eq!(desk.ask().card.state, CardState::Open);
    assert_eq!(desk.picked(0), [false, true]);
    desk.choose(0, 0);
    desk.answer(send);
    let skipped = QuestionResponse::default();
    let sent = vec![picked(0), skipped.clone(), skipped];
    assert_eq!(desk.answers(), [responses(sent)]);
}

#[test]
fn what_an_agent_that_exited_had_asked_is_only_a_record() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    desk.agent_does(&[Step::Exit { code: 0 }]);
    desk.w.advance(READ_MS);
    if let Some(ask) = &desk.pane().asks {
        assert_eq!(ask.card.state, CardState::Dismissed);
        assert_eq!(main(ask), Offer::Hidden);
        assert_eq!(refusal(ask), Offer::Hidden);
        assert_eq!(ask.by_return, Offer::Hidden);
    }
    assert!(
        matches!(desk.composer().restart, Offer::Ready(_)),
        "{:?}",
        desk.pane()
    );
}

// --- leaving it half answered ---------------------------------------------------------

#[test]
fn a_half_written_answer_stays_while_its_ask_is_open() {
    let mut desk = far_away();
    desk.say("start");
    desk.asked("one", three_questions());
    desk.choose(0, 1);
    desk.write_in(AskField::Other(2), "in the spring");
    desk.agent_does(&[crate::support::text("meanwhile")]);
    desk.app.remount();
    assert_eq!(desk.entered(AskField::Other(2)), "in the spring");
    let chat = desk.chat.clone();
    desk.leave();
    desk.w.advance(60 * 60_000);
    desk.open(&chat);
    assert_eq!(desk.picked(0), [false, true]);
    assert_eq!(desk.entered(AskField::Other(2)), "in the spring");
}

#[test]
fn a_half_written_answer_holds_an_update_back_until_it_is_sent() {
    let mut desk = while_it_works();
    desk.asked("one", questions(vec![question("Which?", &["A", "B"])]));
    desk.app.host(HostNews::Update(Some("0.12.0".to_owned())));
    desk.app.host(HostNews::Active(false));
    desk.write_in(AskField::Other(0), "neither");
    let restarts = |desk: &mut Desk| {
        desk.w.advance(60 * 60_000);
        let mut effects = desk.app.effects().into_iter();
        effects.any(|effect| matches!(effect, Effect::Restart { .. }))
    };
    assert!(!restarts(&mut desk));
    desk.answer(send);
    assert!(restarts(&mut desk));
}

#[test]
fn a_half_written_answer_goes_when_its_ask_is_answered_while_nobody_is_there() {
    let mut desk = far_away();
    desk.say("start");
    desk.asked("one", three_questions());
    desk.choose(0, 1);
    let chat = desk.chat.clone();
    desk.leave();
    desk.w.advance(60 * 60_000);
    desk.studio.agent_stops_asking(&desk.agent, "one");
    desk.asked("two", three_questions());
    desk.open(&chat);
    assert_eq!(desk.ask().card.key, "two");
    assert_eq!(desk.picked(0), [false, false]);
}

// --- one question after another ---------------------------------------------------------

/// The phone with this asked in the chat that is open.
fn asked_on_a_phone(ask: Ask) -> Phone {
    let phone = on_a_phone();
    phone.studio.agent_asks(&phone.agent, "one", ask);
    phone
}

impl Phone {
    fn ask(&self) -> &AsksView {
        self.pane().asks.as_ref().expect("an ask stands")
    }

    fn answer(&mut self, offer: impl Fn(&AsksView) -> Offer<Act, Why>) {
        let offer = offer(self.ask());
        self.press(&offer);
    }

    fn answers(&self) -> Vec<Answer> {
        answers_to(self.studio, &self.agent)
    }

    /// The question in front, or none over the review.
    fn at(&self) -> Option<u32> {
        let questions = self.ask().questions.as_ref().unwrap();
        (!questions.reviewing).then_some(questions.step)
    }
}

#[test]
fn a_tap_answers_a_lone_plain_question() {
    let mut phone = asked_on_a_phone(questions(vec![question("Which?", &["red", "blue"])]));
    assert!(phone.ask().questions.as_ref().unwrap().picking_answers);
    phone.answer(|ask| picks(ask, 0, 1));
    assert_eq!(phone.answers(), [responses(vec![picked(1)])]);
}

#[test]
fn previews_can_be_read_before_choosing_and_choosing_waits_for_a_send() {
    let mut asked = question("Which?", &["wide", "tall"]);
    asked.options[0].preview = "[    ]".to_owned();
    asked.options[1].preview = "[]".to_owned();
    let mut phone = asked_on_a_phone(questions(vec![asked]));
    let each = |ask: &AsksView| ask.questions.as_ref().unwrap().each[0].clone();
    assert_eq!(each(phone.ask()).preview, Some(0));
    phone.answer(|ask| each(ask).options[1].look.clone());
    assert_eq!(each(phone.ask()).preview, Some(1));
    assert!(
        each(phone.ask())
            .options
            .iter()
            .all(|option| !option.picked)
    );
    phone.answer(|ask| picks(ask, 0, 0));
    assert_eq!(phone.answers(), []);
    phone.answer(|ask| each(ask).next);
    assert_eq!(phone.answers(), [responses(vec![picked(0)])]);
}

#[test]
fn an_answer_changed_afterwards_leads_back_to_the_review() {
    let mut phone = asked_on_a_phone(three_questions());
    let each = |ask: &AsksView, at: usize| ask.questions.as_ref().unwrap().each[at].clone();
    assert_eq!(phone.at(), Some(0));
    phone.answer(|ask| picks(ask, 0, 0));
    assert_eq!(phone.at(), Some(1));
    phone.answer(|ask| each(ask, 1).skip);
    assert_eq!(phone.at(), Some(2));
    phone.answer(|ask| ask.back.clone());
    assert_eq!(phone.at(), Some(1));
    phone.answer(|ask| each(ask, 2).go);
    phone.answer(|ask| picks(ask, 2, 1));
    assert_eq!(phone.at(), None);
    let summaries = || {
        let all = phone.ask().questions.as_ref().unwrap();
        all.each.iter().map(|one| one.summary.clone()).collect()
    };
    let answered = |label: &str| QuestionAnswerSummary::Answered {
        labels: vec![label.to_owned()],
        other: None,
    };
    let skipped = QuestionAnswerSummary::Skipped;
    let shown: Vec<_> = summaries();
    assert_eq!(shown, [answered("red"), skipped, answered("later")]);
    phone.answer(|ask| each(ask, 0).go);
    phone.answer(|ask| picks(ask, 0, 1));
    assert_eq!(phone.at(), None);
    phone.answer(send);
    let sent = vec![picked(1), QuestionResponse::default(), picked(1)];
    assert_eq!(phone.answers(), [responses(sent)]);
}

#[test]
fn an_answer_of_ones_own_is_asked_for_first() {
    let mut phone = asked_on_a_phone(questions(vec![question("Which?", &["red", "blue"])]));
    let each = |ask: &AsksView| ask.questions.as_ref().unwrap().each[0].clone();
    assert_eq!(each(phone.ask()).other, None);
    phone.answer(|ask| each(ask).something_else);
    assert!(each(phone.ask()).other.is_some());
    phone.answer(|ask| each(ask).something_else);
    assert_eq!(each(phone.ask()).other, None);
}

#[test]
fn a_note_opened_by_its_key_takes_the_keys_from_the_list_of_agents() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    desk.app.click_into(Some(KeysTarget::Agents));
    desk.w.advance(READ_MS);
    desk.answer(|ask| ask.by_escape.clone());
    let note = KeysTarget::Field(desk.ask_field(AskField::Note));
    assert_eq!(desk.app.keys(), Some(note));
}

#[test]
fn a_note_that_is_sent_gives_its_keys_to_the_ask_and_then_to_the_message() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    desk.answer(|ask| ask.refusals[1].press.clone());
    let note = KeysTarget::Field(desk.ask_field(AskField::Note));
    assert_eq!(desk.app.keys(), Some(note));
    let held = desk.hold_request(Kind::SendInput);
    let press = desk
        .ask()
        .note
        .as_ref()
        .expect("it is open")
        .send
        .press
        .clone();
    desk.app.press(&press);
    desk.w.until_held(&held);
    assert_eq!(desk.ask().card.state, CardState::Sending);
    let ask = KeysTarget::Ask(desk.chat.clone());
    assert_eq!(desk.app.keys(), Some(ask), "its field is shut");
    desk.w.release(held);
    desk.w.settle();
    let message = KeysTarget::Field(FieldId::Message(desk.chat.clone()));
    assert_eq!(desk.app.keys(), Some(message));
}

#[test]
fn a_note_that_is_opened_takes_the_keys_and_gives_them_back_to_the_ask() {
    let mut desk = while_it_works();
    desk.asked("one", to_run("ls"));
    let ask = KeysTarget::Ask(desk.chat.clone());
    desk.answer(|ask| ask.refusals[1].press.clone());
    let note = KeysTarget::Field(desk.ask_field(AskField::Note));
    assert_eq!(desk.app.keys(), Some(note));
    desk.answer(|ask| ask.back.clone());
    assert_eq!(desk.app.keys(), Some(ask));
}
