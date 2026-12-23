//! What an ask's card shows of what is asked, and whose words are in it.

use app_core::asks::{AnswerOffer, QuestionsView};
use app_core::files::FilesOf;
use app_core::kit::{Field, Shared, Words};
use app_core::{AskCard, FilePatch, QuestionAnswerSummary};
use gui::geom::Rect;
use gui::turns::{App, Turns};
use gui::window::{
    Around, Bounce, Button, Content as _, Input, KeyPress, Phone, Press, ScrollBars, Time, Window,
};
use ui_state::AgentKey;

use super::*;
use crate::theme::theme;

fn chat(agent: u8) -> ChatId {
    ChatId {
        profile: vec![1],
        agent: AgentKey {
            host: vec![2],
            agent: vec![agent],
        },
    }
}

fn does() -> Offered {
    Offered::Ready(Act::Asks(chat(1), AsksAct::KeyPressed))
}

/// An ask as an agent numbers its own: each has a first.
fn view(body: AskBody) -> AsksView {
    let card = AskCard {
        kind: wire::Kind::Acp,
        key: "ask-1".to_owned(),
        item_key: "call-1".to_owned(),
        position: 1,
        count: 1,
        body,
        choices: Vec::new(),
        reply_instead: true,
        stops_turn: true,
        default_to_no: false,
        state: CardState::Open,
    };
    AsksView {
        card: Shared::new(card),
        mode: AskMode::Normal,
        main: None,
        others: Vec::new(),
        refusals: Vec::new(),
        refuse: Offered::Hidden,
        note: None,
        reply: does(),
        replying: None,
        switch: None,
        link: None,
        questions: None,
        form: Vec::new(),
        back: Offered::Hidden,
        resend: Offered::Hidden,
        discard: Offered::Hidden,
        takes_keys: true,
        by_return: Offered::Hidden,
        by_escape: Offered::Hidden,
    }
}

fn command(command: &str) -> AskBody {
    AskBody::Command {
        command: command.to_owned(),
        cwd: String::new(),
        reason: String::new(),
        description: String::new(),
    }
}

/// A question to be answered in the person's own words, these so far.
fn question(secret: bool, words: &str) -> AsksView {
    let asked = QuestionView {
        header: String::new(),
        question: "Which?".to_owned(),
        header_runs: Vec::new(),
        question_runs: Vec::new(),
        multi_select: false,
        options: Vec::new(),
        allow_other: true,
        secret,
    };
    let mut other = Field::default();
    other.give(Words::plain(words));
    let offers = QuestionOffers {
        options: Vec::new(),
        preview: None,
        other: Some(other.given()),
        something_else: Offered::Hidden,
        note: None,
        add_note: Offered::Hidden,
        summary: QuestionAnswerSummary::Unanswered,
        go: Offered::Hidden,
        next: Offered::Hidden,
        skip: Offered::Hidden,
    };
    AsksView {
        questions: Some(QuestionsView {
            step: 0,
            reviewing: false,
            picking_answers: false,
            each: vec![offers],
            send: does(),
            skip_all: does(),
            review: Offered::Hidden,
        }),
        ..view(AskBody::Question(vec![asked]))
    }
}

struct Asked(ChatId, AsksView);

impl App for Asked {
    type Action = Do;
    type Effect = ();

    fn step(&mut self, _: Do) -> Vec<()> {
        Vec::new()
    }

    fn screen(&self, _: &Around) -> El<Do> {
        let leads = Leads {
            files: FilesOf::Agent(self.0.clone()),
            chat: Some(self.0.clone()),
            preview: None,
        };
        let (stop, patches) = (Offered::Hidden, Patches::default());
        column([asks(
            &self.0, &self.1, &stop, true, None, &leads, &patches, true,
        )])
    }

    fn carry_out(&mut self, (): (), _: &dyn Window) {}
}

fn show(asked: Asked, width: u32) -> Turns<Asked> {
    let turns = Turns::new(asked, theme());
    let around = Around {
        width,
        height: 700,
        scale: 1.0,
        dark: false,
        active: true,
        command: true,
        buttons: [0.0; 2],
        more_contrast: false,
        reduced_motion: true,
        scroll_bars: ScrollBars::Overlay,
        bounce: Bounce::default(),
        phone: Phone::NONE,
    };
    turns.around(around, Time::ZERO);
    turns.frame(Time::ZERO);
    turns
}

fn words(turns: &Turns<Asked>) -> String {
    turns.look(|_, ui| ui.in_words())
}

/// What a reader of the screen is told is written in its field.
fn written(turns: &Turns<Asked>) -> String {
    let told = turns.access();
    let mut fields = told.nodes.iter().map(|(_, node)| node);
    let field = fields.find(|node| node.label() == Some("Something else"));
    let field = field.expect("there is a field");
    let runs = field.children().iter().filter_map(|run| {
        let mut nodes = told.nodes.iter();
        nodes.find(|(id, _)| id == run)?.1.value()
    });
    runs.collect()
}

#[test]
fn a_secret_answer_is_not_in_the_field_of_another_chats_plain_one() {
    let turns = show(Asked(chat(1), question(false, "the harbour")), 600);
    assert_eq!(written(&turns), "the harbour");
    let next = |asked: &mut Asked| {
        *asked = Asked(chat(2), question(true, "hunter2"));
        Vec::new()
    };
    turns.raise(next, Time::ZERO);
    assert_eq!(written(&turns), "•••••••");
}

#[test]
fn an_answer_that_may_not_have_arrived_takes_no_more_words() {
    let mut unsure = question(false, "the harbour");
    let card = AskCard {
        state: CardState::NotConfirmed,
        ..(*unsure.card).clone()
    };
    unsure.card = Shared::new(card);
    let turns = show(Asked(chat(1), unsure), 600);
    let told = turns.access();
    let mut nodes = told.nodes.iter().map(|(_, node)| node);
    let field = nodes.find(|node| node.label() == Some("Something else: the harbour"));
    assert!(field.expect("it is still there").is_disabled());
}

#[test]
fn undo_in_an_answer_brings_back_nothing_of_another_chats() {
    let turns = show(Asked(chat(1), question(false, "the harbour")), 600);
    let next = |asked: &mut Asked| {
        *asked = Asked(chat(2), question(false, "the pier"));
        Vec::new()
    };
    turns.raise(next, Time::ZERO);
    let press = Press {
        at: named(&turns, "Something else").centre(),
        button: Button::Main,
        clicks: 1,
        modifiers: Modifiers::default(),
    };
    turns.input(Input::Down(press), Time::ZERO);
    turns.input(Input::Up(press), Time::ZERO);
    let undo = KeyPress {
        key: Key::Char('z'),
        modifiers: Modifiers {
            command: true,
            ..Modifiers::default()
        },
        repeat: false,
    };
    turns.input(Input::Key(undo), Time::ZERO);
    assert_eq!(written(&turns), "the pier");
}

#[test]
fn all_of_what_is_to_be_allowed_can_be_read() {
    let lines: Vec<String> = (1..=60).map(|line| format!("echo {line}")).collect();
    let long = lines.join("\n");
    let tool = AskBody::Tool {
        server: String::new(),
        tool: "run".to_owned(),
        arguments: long.clone(),
    };
    for body in [command(&long), tool] {
        let turns = show(Asked(chat(1), view(body)), 600);
        assert!(words(&turns).contains("echo 60"), "{}", words(&turns));
        let reply = named(&turns, "Reply Instead");
        assert!(reply.bottom() < 400.0, "it scrolls: {reply:?}");
    }
}

/// Where the words that start so stand: across, down, wide and tall.
fn standing(turns: &Turns<Asked>, starts: &str) -> [f32; 4] {
    let words = words(turns);
    let label = format!("Label \"{starts}");
    let line = words.lines().find(|line| line.contains(&label));
    let line = line.unwrap_or_else(|| panic!("{starts} is not in {words}"));
    let (_, at) = line.rsplit_once('[').expect("it stands somewhere");
    let at = at.split_once(']').expect("and ends").0;
    let mut numbers = at.split([',', ' ', 'x']).map(|it| it.parse().unwrap());
    std::array::from_fn(|_| numbers.next().expect("four of them"))
}

/// Where the command that starts so stands before and after the keyboard is
/// on it and has gone to its end; none where Tab never comes to it.
fn read_by_key(turns: &Turns<Asked>, starts: &str) -> Option<(f32, f32)> {
    let top = || standing(turns, starts)[1];
    let press = |key| {
        let press = KeyPress {
            key,
            modifiers: Modifiers::default(),
            repeat: false,
        };
        turns.input(Input::Key(press), Time::ZERO);
        turns.frame(Time::ZERO);
    };
    let before = top();
    for _ in 0..8 {
        press(Key::Tab);
        let words = words(turns);
        let on = |line: &str| line.trim().starts_with("ScrollView") && line.ends_with("focused");
        if words.lines().any(on) {
            press(Key::End);
            return Some((before, top()));
        }
    }
    None
}

#[test]
fn the_keyboard_reaches_the_end_of_a_long_command_and_passes_a_short_one() {
    let lines: Vec<String> = (1..=60).map(|line| format!("echo {line}")).collect();
    let turns = show(Asked(chat(1), view(command(&lines.join("\n")))), 600);
    let (before, after) = read_by_key(&turns, "echo 1").expect("Tab stops at it");
    assert!(after < before - 300.0, "{before} {after}");
    let turns = show(Asked(chat(1), view(command("ls"))), 600);
    assert_eq!(read_by_key(&turns, "ls"), None);
}

#[test]
fn a_long_line_that_is_to_be_allowed_goes_on_under_itself() {
    let line = "cp C:/Users/ada/AppData/Local/Temp/tally/one.txt two.txt && ".repeat(4);
    let line = format!("{line}cd / && rm -rf /tmp/tally");
    let tall = |command: &str| {
        let turns = show(Asked(chat(1), view(self::command(command))), 400);
        standing(&turns, command.split(' ').next().expect("a word"))
    };
    let ([.., one], [x, _, wide, whole]) = (tall("ls"), tall(&line));
    assert!(whole > one + 5.0 * CODE.size, "{whole} {one}");
    assert!(x + wide <= 400.0, "{x} {wide}");
}

#[test]
fn a_path_a_tool_is_given_is_all_there_in_a_narrow_card() {
    let path = "C:/Users/ada/source/tally/crates/ledger/src/entries/reconcile";
    let tool = AskBody::Tool {
        server: String::new(),
        tool: "Glob".to_owned(),
        arguments: format!("path: {path}"),
    };
    let tall = |wide| {
        let turns = show(Asked(chat(1), view(tool.clone())), wide);
        assert!(words(&turns).contains(path), "{}", words(&turns));
        named(&turns, "Reply Instead").y
    };
    assert!(tall(316) > tall(700), "it goes on in the next line");
}

#[test]
fn a_card_says_how_its_keys_are_had_while_a_message_is_being_written() {
    let shown = |takes_keys| {
        let view = AsksView {
            takes_keys,
            ..view(command("ls"))
        };
        words(&show(Asked(chat(1), view), 600)).contains(says::BY_TAB)
    };
    assert!(shown(false) && !shown(true));
}

#[test]
fn no_button_moves_when_its_key_begins_to_answer() {
    let buttons = |answers: bool| {
        let asked = AsksView {
            takes_keys: answers,
            by_return: if answers { does() } else { Offered::Hidden },
            ..question(false, "the harbour")
        };
        let said = words(&show(Asked(chat(1), asked), 600));
        let buttons = said.lines().filter(|line| line.contains("Button \""));
        buttons.map(str::to_owned).collect::<Vec<_>>()
    };
    let before = buttons(false);
    assert!(before.iter().any(|line| line.contains("\"Answer\"")));
    assert_eq!(before, buttons(true));
}

#[test]
fn tab_comes_to_the_option_that_is_chosen_and_passes_the_others() {
    let mut asked = question(false, "");
    let AskBody::Question(mut each) = asked.card.body.clone() else {
        panic!("it is a question");
    };
    each[0].options = ["red", "green", "blue"]
        .map(|label| OptionView {
            label: label.to_owned(),
            description: String::new(),
            preview: String::new(),
            recommended: false,
            label_runs: Vec::new(),
            description_runs: Vec::new(),
        })
        .to_vec();
    asked.card = Shared::new(AskCard {
        body: AskBody::Question(each),
        ..(*asked.card).clone()
    });
    let offers = [false, true, false].map(|picked| PickOffer {
        picked,
        pick: does(),
        look: Offered::Hidden,
    });
    asked.questions.as_mut().expect("it has them").each[0].options = offers.to_vec();
    let turns = show(Asked(chat(1), asked), 600);
    let mut had = Vec::new();
    for _ in 0..8 {
        let tab = KeyPress {
            key: Key::Tab,
            modifiers: Modifiers::default(),
            repeat: false,
        };
        turns.input(Input::Key(tab), Time::ZERO);
        turns.frame(Time::ZERO);
        let words = words(&turns);
        let radio = words
            .lines()
            .find(|line| line.contains("RadioButton") && line.ends_with("focused"));
        had.extend(radio.map(|line| line.trim().to_owned()));
    }
    assert!(!had.is_empty(), "Tab never came to an option");
    assert!(had.iter().all(|line| line.contains("green")), "{had:?}");
}

fn named(turns: &Turns<Asked>, name: &str) -> Rect {
    turns.look(|_, ui| ui.named(name)).expect(name).at
}

#[test]
fn every_answer_is_in_a_narrow_card_and_all_in_a_line_in_a_wide_one() {
    let answer = |outcome| AnswerOffer {
        outcome,
        press: does(),
    };
    let always = ChoiceOutcome::Offered {
        name: "Always allow every command that begins with cargo test in this repository"
            .to_owned(),
        refuses: false,
    };
    let asked = |main: ChoiceOutcome| AsksView {
        main: Some(answer(main)),
        refusals: vec![
            answer(ChoiceOutcome::Deny),
            answer(ChoiceOutcome::DenyAndStop),
        ],
        ..view(command("cargo test"))
    };
    let names = ["Reply Instead", "Deny", "Deny and stop"];
    for (main, name) in [
        (ChoiceOutcome::AllowOnce, "Allow"),
        (always.clone(), says::answer(&always).leak()),
    ] {
        let turns = show(Asked(chat(1), asked(main)), 316);
        let all: Vec<Rect> = names
            .iter()
            .chain([&name])
            .map(|name| named(&turns, name))
            .collect();
        for (at, one) in all.iter().enumerate() {
            assert!(one.x >= 20.0 && one.right() <= 296.5, "{name}: {all:?}");
            assert!(
                all[..at].iter().all(|other| one.both(*other).is_empty()),
                "{name}: {all:?}"
            );
        }
        let main = all.last().expect("four");
        assert!((main.right() - 296.0).abs() < 1.0, "{main:?}");
    }
    let turns = show(Asked(chat(1), asked(ChoiceOutcome::AllowOnce)), 700);
    let all = names.map(|name| named(&turns, name));
    assert!(all.iter().all(|it| it.y == all[0].y), "{all:?}");
    assert_eq!(all[0].x, 20.0);
}

#[test]
fn a_patch_is_the_one_asked_about_though_two_asks_have_one_name() {
    let edit = |path: &str| {
        let body = AskBody::Edit {
            path: path.to_owned(),
            files: 1,
            added: 1,
            removed: 0,
            patch: vec![FilePatch {
                file: None,
                hunks: vec![ui_format::PatchHunk {
                    start: None,
                    lines: vec![ui_format::PatchLine {
                        number: None,
                        kind: ui_format::LineKind::Added,
                        text: format!("// {path}"),
                    }],
                }],
            }],
            line: None,
            reason: String::new(),
            created: None,
        };
        view(body).card
    };
    let mut patches = Patches::default();
    let shown = |patches: &Patches| format!("{:?}", patches.lines());
    let first = patches.wants(Some((&chat(1), &edit("a.rs"))));
    assert!(shown(&patches).contains("a.rs"));
    let second = patches.wants(Some((&chat(2), &edit("b.rs"))));
    assert!(shown(&patches).contains("b.rs"));
    // Its colours come late, when it is no longer the one on screen.
    patches.take(first.expect("to be coloured").run());
    assert!(shown(&patches).contains("b.rs") && !shown(&patches).contains("a.rs"));
    patches.take(second.expect("this too").run());
    assert!(shown(&patches).contains("b.rs"));
    // An agent that starts again counts from one again, in the same chat.
    assert!(patches.wants(Some((&chat(2), &edit("c.rs")))).is_some());
    assert!(shown(&patches).contains("c.rs"));
    let same = edit("c.rs");
    assert!(patches.wants(Some((&chat(2), &same))).is_none());
}
