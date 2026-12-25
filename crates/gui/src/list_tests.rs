//! The list on made-up rows.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use crate::code::code;
use crate::color::Shade;
use crate::el::*;
use crate::geom::point;
use crate::list::{Go, List, Pick, Reading, RowId, Spot, To, list};
use crate::text::{Type, span};
use crate::turns::{App, Turns};
use crate::ui::{Theme, Ui};
use crate::window::*;

const INK: Shade = Shade::hex(0x111111, 0xEEEEEE);
const HEIGHT: u32 = 300;

const AROUND: Around = Around {
    width: 400,
    height: HEIGHT,
    scale: 1.0,
    buttons: [0.0; 2],
    dark: false,
    more_contrast: false,
    reduced_motion: false,
    scroll_bars: ScrollBars::Overlay,
    bounce: Bounce::Long,
    active: true,
    command: false,
    phone: Phone::NONE,
};

/// Part of a row: a box this tall, or words.
#[derive(Clone, Debug, PartialEq)]
enum Block {
    Box(f32),
    Words(String),
    Code(String),
    /// Words with something beside them that is not part of them.
    Numbered(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Line {
    id: u32,
    /// Moves with every change to it, and is part of its blocks' names.
    version: u32,
    blocks: Vec<(u32, Block)>,
    /// Shown under the others while it is open.
    folded: Option<(bool, f32)>,
    /// The row that stays as it is opened, if not this one.
    holds: Option<u32>,
    head: bool,
    notice: bool,
}

fn line(id: u32, height: f32) -> Line {
    Line {
        id,
        version: 0,
        blocks: vec![(0, Block::Box(height))],
        folded: None,
        holds: None,
        head: false,
        notice: false,
    }
}

thread_local! {
    /// How many rows were told apart from others.
    static ASKED: Cell<usize> = const { Cell::new(0) };
}

fn row_id(line: &Rc<Line>) -> RowId {
    ASKED.set(ASKED.get() + 1);
    RowId::of(line.id)
}

fn view(line: &Rc<Line>) -> El<Do> {
    let id = line.id;
    let block = |(at, block): &(u32, Block)| {
        let el = match block {
            Block::Box(height) => layers([]).height(*height),
            Block::Words(said) => words(span(said.clone(), Type::words(13.0), INK)),
            Block::Code(said) => code(said.as_str(), Type::words(13.0), INK)
                .leading(20.0)
                .wraps()
                .el("code"),
            Block::Numbered(said) => row([
                layers([]).size(30.0, 20.0).aside(),
                words(span(said.clone(), Type::words(13.0), INK)).grow(),
            ]),
        };
        el.id(at).name(format!("{id}/{at}"))
    };
    let blocks = line.blocks.iter().map(block);
    let fold = line.folded.map(|(open, height)| {
        let button = layers([])
            .height(20.0)
            .id("fold")
            .name(format!("fold {id}"))
            .press(Offer::Ready(Do::Fold(id)));
        let button = match line.holds {
            Some(row) => button.holds(RowId::of(row)),
            None => button,
        };
        let work = match open {
            true => layers([]).height(height).name(format!("{id}/work")),
            false => nothing(),
        };
        column([button, work])
    });
    let fold = fold.unwrap_or_else(nothing);
    column(blocks.chain([fold.id("folds")])).name(format!("row {id} v{}", line.version))
}

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Fold(u32),
    Told(Seen),
    Picked(u32, u32, bool),
    Key(Key),
}

#[derive(Clone, Debug, PartialEq)]
struct Seen {
    at_end: bool,
    row: Option<u32>,
    below: f32,
    seen: Vec<u32>,
    wants_before: bool,
    /// It has gone where it was first told to.
    went: bool,
    by_reader: bool,
}

/// What a test asks of its list.
type Dressed = fn(List<Do, Rc<Line>>) -> List<Do, Rc<Line>>;

struct Made {
    lines: Rc<Vec<Rc<Line>>>,
    go: Option<Go>,
    above: f32,
    under: f32,
    selects: bool,
    gone: bool,
    list: Dressed,
    told: Vec<Seen>,
    picked: Vec<(u32, u32, bool)>,
    keys: Vec<Key>,
    /// What it is asked is answered later, by another change.
    late: bool,
    stays: bool,
}

impl App for Made {
    type Action = Do;
    type Effect = ();

    fn step(&mut self, action: Do) -> Vec<()> {
        self.stays = self.late;
        match action {
            Do::Fold(_) if self.late => {}
            Do::Fold(id) => self.change(id, |line| {
                let (open, _) = line.folded.as_mut().expect("it folds");
                *open = !*open;
            }),
            Do::Told(seen) => self.told.push(seen),
            Do::Picked(from, to, dragged) => self.picked.push((from, to, dragged)),
            Do::Key(key) => self.keys.push(key),
        }
        Vec::new()
    }

    fn stays(&mut self) -> bool {
        std::mem::take(&mut self.stays)
    }

    fn screen(&self, _: &Around) -> El<Do> {
        if self.gone {
            return column([]);
        }
        let rows = list("rows", self.lines.clone(), row_id, view)
            .go(self.go)
            .notices(|line| line.notice);
        let rows = (self.list)(rows).el();
        column([
            layers([]).height(self.above),
            if self.selects { rows.selects() } else { rows },
            layers([]).height(self.under),
            layers([]).over_more(),
        ])
    }

    fn carry_out(&mut self, (): (), _: &dyn Window) {}
}

impl Made {
    fn lines(&mut self) -> &mut Vec<Rc<Line>> {
        Rc::make_mut(&mut self.lines)
    }

    fn change(&mut self, id: u32, change: impl FnOnce(&mut Line)) {
        let line = self.lines().iter_mut().find(|line| line.id == id);
        let line = Rc::make_mut(line.expect("it is there"));
        line.version += 1;
        change(line);
    }
}

struct Screen {
    turns: Turns<Made>,
    now: Time,
    around: Around,
    went: u64,
}

fn many(rows: Range<u32>, height: f32) -> Vec<Line> {
    rows.map(|id| line(id, height)).collect()
}

fn shown(lines: Vec<Line>, list: Dressed) -> Screen {
    shown_in(AROUND, lines, list)
}

fn shown_in(around: Around, lines: Vec<Line>, list: Dressed) -> Screen {
    let made = Made {
        lines: Rc::new(lines.into_iter().map(Rc::new).collect()),
        go: None,
        above: 0.0,
        under: 0.0,
        selects: false,
        gone: false,
        list,
        told: Vec::new(),
        picked: Vec::new(),
        keys: Vec::new(),
        late: false,
        stays: false,
    };
    let theme = Theme {
        dim: INK,
        ground: Shade::hex(0xFFFFFF, 0),
        ring: INK,
        scroll_bar: INK,
        wash: INK,
        idle_wash: INK,
        help: |help| words(span(help.to_owned(), Type::words(13.0), INK)),
    };
    let screen = Screen {
        turns: Turns::new(made, theme),
        now: Time::ZERO,
        around,
        went: 0,
    };
    screen.turns.around(around, Time::ZERO);
    screen
}

const MS: Duration = Duration::from_millis(1);

impl Screen {
    fn ui<R>(&self, look: impl FnOnce(&mut Ui<Do>) -> R) -> R {
        self.turns.look(|_, ui| look(ui))
    }

    /// Where something starts, in pixels.
    fn try_top(&self, name: &str) -> Option<i32> {
        let scale = self.around.scale;
        self.ui(|ui| {
            let places = ui.level(Time::ZERO);
            let found = places.places.iter().find(|it| it.node.name() == name);
            found.map(|place| (place.at.y * scale).round() as i32)
        })
    }

    fn top(&self, name: &str) -> i32 {
        self.try_top(name)
            .unwrap_or_else(|| panic!("no {name:?} in {:?}", self.names()))
    }

    fn row(&self, id: u32) -> i32 {
        self.top(&format!("{id}/0"))
    }

    fn names(&self) -> Vec<String> {
        self.ui(|ui| {
            let seen = ui.all_seen();
            let rows = seen.into_iter().filter(|it| it.name.starts_with("row "));
            rows.map(|it| it.name).collect()
        })
    }

    fn change(&self, change: impl FnOnce(&mut Made) + 'static) {
        let step = |made: &mut Made| {
            change(made);
            Vec::new()
        };
        self.turns.raise(step, self.now);
    }

    fn made<R>(&self, look: impl FnOnce(&Made) -> R) -> R {
        self.turns.look(|made, _| look(made))
    }

    fn push(&self, lines: Vec<Line>) {
        self.change(|made| made.lines().extend(lines.into_iter().map(Rc::new)));
    }

    fn put_first(&self, lines: Vec<Line>) {
        self.change(|made| {
            made.lines().splice(0..0, lines.into_iter().map(Rc::new));
        });
    }

    fn scroll(&self, by: f32, how: Scrolling) {
        let scroll = Scroll {
            at: point(50.0, 100.0),
            by: point(0.0, by),
            how,
        };
        self.turns.input(Input::Scroll(scroll), self.now);
    }

    fn wheel(&mut self, by: f32) {
        self.scroll(by, Scrolling::Wheel);
        self.pass(500);
    }

    /// Lets time pass, with a frame whenever one is wanted.
    fn pass(&mut self, ms: u32) {
        let until = self.now + ms * MS;
        loop {
            self.turns.frame(self.now);
            match self.turns.wants().frame {
                Some(at) if at <= until => self.now = at.max(self.now + 8 * MS).min(until),
                _ => self.now = until,
            }
            if self.now >= until {
                break;
            }
        }
        self.turns.frame(self.now);
    }

    fn go(&mut self, to: To) {
        self.went += 1;
        let go = Go::once(self.went, to);
        self.change(move |made| made.go = Some(go));
    }

    fn key_with(&mut self, key: Key, modifiers: Modifiers) {
        let press = KeyPress {
            key,
            modifiers,
            repeat: false,
        };
        self.turns.input(Input::Key(press), self.now);
    }

    fn key(&mut self, key: Key) {
        self.key_with(key, Modifiers::default());
        self.pass(500);
    }

    fn around(&mut self, change: impl FnOnce(&mut Around)) {
        change(&mut self.around);
        self.turns.around(self.around, self.now);
    }

    fn pointer(&self, y: f32, x: f32, how: fn(Press) -> Input) {
        let press = Press {
            at: point(x, y),
            button: Button::Main,
            clicks: 1,
            modifiers: Modifiers::default(),
        };
        self.turns.input(how(press), self.now);
    }

    fn press(&self, name: &str) {
        let y = self.top(name) as f32 + 5.0;
        self.pointer(y, 50.0, Input::Down);
        self.pointer(y, 50.0, Input::Up);
    }

    fn told(&self) -> Seen {
        self.made(|made| made.told.last().expect("it said something").clone())
    }

    /// The bar's start and end, as it is painted.
    fn bar(&self) -> Option<[f32; 2]> {
        use crate::paint::{Layer, What};
        let frame = self.turns.frame(self.now);
        let paints = frame.layers.iter().flat_map(|layer| match layer {
            Layer::Paint(paints) => &paints[..],
            Layer::Page(_) => &[],
        });
        let mut shapes = paints.filter_map(|paint| match paint.what {
            What::Shape(shape) if shape.at.rect.x > 380.0 => Some(shape.at.rect),
            _ => None,
        });
        shapes.next().map(|at| [at.y, at.bottom()])
    }
}

fn chat(list: List<Do, Rc<Line>>) -> List<Do, Rc<Line>> {
    list.follows().pages().tells(told)
}

fn plain(list: List<Do, Rc<Line>>) -> List<Do, Rc<Line>> {
    list.pages().tells(told)
}

fn told(reading: Reading<'_, Rc<Line>>) -> Vec<Do> {
    vec![Do::Told(Seen {
        at_end: reading.at_end,
        row: reading.row.map(|line| line.id),
        below: reading.below,
        seen: reading.seen.iter().map(|line| line.id).collect(),
        wants_before: reading.wants_before,
        went: reading.went_for(1_u64),
        by_reader: reading.by_reader,
    })]
}

// Whether the reader follows the end.

#[test]
fn a_reader_at_the_end_stays_there_as_rows_come_and_one_in_history_does_not_move() {
    let mut screen = shown(many(0..50, 20.0), chat);
    assert_eq!(screen.row(49), 280, "it opens at its end");
    screen.push(many(50..52, 30.0));
    assert_eq!(screen.row(51), 270);
    screen.change(|made| made.change(51, |line| line.blocks[0].1 = Block::Box(90.0)));
    assert_eq!(screen.row(51), 210, "and as the last one grows");
    screen.wheel(100.0);
    assert_eq!(screen.row(51), 310);
    assert!(!screen.told().at_end);
    screen.push(many(52..60, 30.0));
    screen.change(|made| made.change(51, |line| line.blocks[0].1 = Block::Box(200.0)));
    assert_eq!(screen.row(51), 310);
}

#[test]
fn what_streams_in_at_the_end_is_told_of_once_it_pauses() {
    let mut screen = shown(many(0..50, 20.0), chat);
    screen.pass(300);
    let so_far = screen.made(|made| made.told.len());
    for id in 50..70 {
        screen.push(many(id..id + 1, 20.0));
        screen.pass(20);
    }
    assert_eq!(screen.made(|made| made.told.len()), so_far);
    screen.pass(250);
    assert_eq!(screen.made(|made| made.told.len()), so_far + 1);
    assert_eq!(screen.told().row, Some(55), "the top of what shows now");
}

#[test]
fn a_reader_who_comes_within_the_slack_follows_again_at_once() {
    let mut screen = shown(many(0..50, 20.0), chat);
    screen.wheel(100.0);
    assert!(!screen.told().at_end);
    screen.scroll(-75.0, Scrolling::Momentum);
    assert!(!screen.told().at_end, "25 above the end");
    screen.scroll(-1.0, Scrolling::Momentum);
    assert!(screen.told().at_end, "24 above it, while it still coasts");
    assert_eq!(screen.row(49), 304);
    screen.push(many(50..51, 20.0));
    assert_eq!(screen.row(49), 304, "not pulled down while they move it");
    screen.pass(300);
    assert_eq!(screen.row(50), 280, "and there once they rest");
}

#[test]
fn a_finger_resting_on_the_pad_still_moves_the_list_until_it_is_lost() {
    let mut screen = shown(many(0..50, 20.0), chat);
    screen.scroll(10.0, Scrolling::Fingers);
    screen.push(many(50..51, 20.0));
    screen.pass(900);
    assert_eq!(screen.row(49), 290, "held under the finger");
    screen.pass(300);
    assert_eq!(screen.row(50), 280, "nothing more was heard of it");
}

#[test]
fn a_list_left_while_it_still_moves_says_how_far_it_had_come() {
    let mut screen = shown(vec![line(0, 9_000.0), line(1, 20.0)], chat);
    screen.scroll(400.0, Scrolling::Fingers);
    screen.pass(16);
    screen.scroll(700.0, Scrolling::Fingers);
    screen.pass(16);
    let at = screen.row(0) as f32;
    assert_ne!(screen.told().below, at, "it is not said at every step");
    screen.turns.leave(screen.now);
    assert_eq!(screen.told().below, at, "its whole window went");
    screen.scroll(700.0, Scrolling::Fingers);
    screen.pass(16);
    let at = screen.row(0) as f32;
    screen.change(|made| made.gone = true);
    screen.pass(16);
    assert_eq!((screen.told().row, screen.told().below), (Some(0), at));
}

#[test]
fn a_move_that_is_not_the_readers_follows_only_by_landing_on_the_end() {
    let mut screen = shown(many(0..50, 20.0), chat);
    screen.wheel(200.0);
    screen.change(|made| made.lines().truncate(43));
    assert!(!screen.told().at_end, "60 above the end");
    screen.change(|made| made.lines().truncate(40));
    assert_eq!(screen.row(39), 280, "the rows ran out under them");
    assert!(screen.told().at_end);
}

#[test]
fn the_newest_is_gone_to_once_for_each_number_and_not_on_the_first_look() {
    let mut screen = shown(many(0..50, 20.0), chat);
    screen.go(To::End);
    screen.wheel(200.0);
    screen.push(many(50..51, 20.0));
    assert_eq!(screen.row(40), 300, "the same number again does nothing");
    screen.go(To::End);
    assert_eq!(screen.row(50), 280);
    assert!(screen.told().at_end);

    // A list made while there is a cause already has not been told to go.
    fn at_ten(list: List<Do, Rc<Line>>) -> List<Do, Rc<Line>> {
        let row = To::Row {
            row: RowId::of(10),
            at: Spot::Line(0.0),
            glides: false,
        };
        chat(list)
            .starts(move |_| row)
            .go(Some(Go::once(7, To::End)))
    }
    let screen = shown(many(0..50, 20.0), at_ten);
    assert_eq!(screen.row(10), 0);
}

#[test]
fn rows_before_the_first_are_asked_for_by_a_reader_near_them_or_where_all_fits() {
    let mut screen = shown(many(0..200, 20.0), chat);
    assert!(!screen.told().wants_before, "a follower only passes them");
    screen.wheel(100_000.0);
    assert!(screen.told().wants_before);
    let asked =
        |screen: &Screen| screen.made(|made| made.told.iter().filter(|it| it.wants_before).count());
    let before = asked(&screen);
    screen.put_first(many(1000..1002, 20.0));
    assert!(
        asked(&screen) > before,
        "still near, so on for the next page"
    );
    let short = shown(many(0..3, 20.0), chat);
    assert!(short.told().wants_before && short.told().at_end);
}

// Where rows stand.

#[test]
fn only_rows_near_the_reader_are_ever_described() {
    let mut screen = shown(many(0..50_000, 20.0), chat);
    let ran = || screen.ui(|ui| ui.ran);
    assert!(ran() < 60, "{} rows", ran());
    let before = ran();
    screen.push(many(50_000..50_001, 20.0));
    assert_eq!(ran(), before + 1, "the new one alone");
    screen.key(Key::Home);
    assert_eq!(screen.row(0), 0);
    assert!(screen.ui(|ui| ui.ran) < before + 80);
}

#[test]
fn a_long_way_describes_only_the_rows_it_comes_to() {
    let lines = (0..50_000).map(|id| line(id, 10.0 + (id % 7) as f32 * 10.0));
    let mut screen = shown(lines.collect(), plain);
    let ran = |screen: &Screen| screen.ui(|ui| ui.ran);
    let before = ran(&screen);
    screen.wheel(-1_000_000.0);
    let came = ran(&screen) - before;
    assert!(came < 300, "{came} rows");
    let first = screen.names()[0].clone();
    screen.wheel(-300.0);
    screen.wheel(300.0);
    assert_eq!(screen.names()[0], first);
    screen.wheel(-1e8);
    assert_eq!(screen.row(49_999), 300 - (10 + (49_999 % 7) * 10));
    screen.wheel(1e8);
    assert_eq!(screen.row(0), 0);
    assert!(ran(&screen) - before < 1_500, "{}", ran(&screen) - before);
}

#[test]
fn a_change_at_the_end_costs_a_long_list_no_more_than_a_short_one() {
    let work = |rows: u32| {
        let mut screen = shown(many(0..rows, 20.0), chat);
        screen.pass(2000);
        let looked = || {
            let heights = |ui: &mut Ui<Do>| {
                let lists = ui.lists.values();
                lists
                    .map(|roll| roll.borrow().heights_read())
                    .sum::<usize>()
            };
            ASKED.get() + screen.ui(heights)
        };
        let before = looked();
        screen.change(move |made| made.change(rows - 1, |_| {}));
        screen.push(many(rows..rows + 1, 20.0));
        screen.turns.frame(screen.now);
        screen.turns.wants();
        looked() - before
    };
    let (short, long) = (work(1_000), work(100_000));
    assert!(long < short * 2, "{short} looks, and {long}");
}

#[test]
fn a_list_can_lose_all_its_rows_while_the_keyboard_is_in_one() {
    let mut lines = many(0..60, 100.0);
    lines[0].folded = Some((false, 10.0));
    let mut screen = shown(lines, plain);
    screen.key(Key::Tab);
    screen.wheel(-3000.0);
    screen.around(|around| around.width = 300);
    assert!(screen.try_top("fold 0").is_some(), "it is kept in place");
    screen.change(|made| made.lines().clear());
    assert_eq!(screen.names(), [""; 0]);
    screen.push(many(0..3, 100.0));
    assert_eq!(screen.names().len(), 3);
}

#[test]
fn rows_wait_at_about_their_height_and_an_end_is_reached_whatever_they_measure() {
    let lines = (0..2000).map(|id| line(id, 5.0 + (id % 37) as f32 * 9.0));
    let mut screen = shown(lines.collect(), plain);
    assert_eq!(screen.row(0), 0);
    screen.key(Key::End);
    let last = 5.0 + (1999 % 37) as f32 * 9.0;
    assert_eq!(screen.row(1999), 300 - last as i32);
    screen.key(Key::Home);
    assert_eq!(screen.row(0), 0);
}

#[test]
fn a_page_landing_above_and_a_late_height_above_leave_the_line_where_it_was() {
    let mut lines = many(0..60, 33.0);
    lines[0].notice = true;
    let mut screen = shown(lines, chat);
    screen.key(Key::Home);
    screen.wheel(-20.0);
    assert_eq!((screen.row(0), screen.row(1)), (-20, 13));
    // The page lands under the notice, not above it.
    screen.change(|made| {
        let page = many(100..140, 47.0).into_iter().map(Rc::new);
        made.lines().splice(1..1, page);
    });
    assert_eq!(screen.row(1), 13);
    screen.wheel(100.0);
    let (seen, late) = (screen.row(139), 130);
    screen.change(move |made| made.change(late, |line| line.blocks[0].1 = Block::Box(500.0)));
    assert_eq!(screen.row(139), seen);
}

#[test]
fn a_row_that_goes_leaves_the_next_in_sight_where_it_was() {
    let mut screen = shown(many(0..60, 40.0), plain);
    screen.wheel(-410.0);
    assert_eq!((screen.row(10), screen.row(11)), (-10, 30));
    screen.change(|made| {
        made.lines().remove(10);
        made.lines()
            .splice(0..0, many(100..105, 40.0).into_iter().map(Rc::new));
    });
    assert_eq!(screen.row(11), 30);
}

/// Where a letter of a block's words stands, in pixels: its line's baseline.
fn letter(screen: &Screen, name: &str, at: usize) -> i32 {
    let scale = screen.around.scale;
    screen.ui(|ui| {
        let places = ui.level(Time::ZERO);
        let place = places.places.iter().find(|it| it.node.name() == name);
        let place = place.expect("it is in place");
        let Is::Words(said) = &place.node.is else {
            panic!("no words")
        };
        let lines = said.borrow_mut().lines(&mut ui.shop.fonts, place.at.width);
        let line = lines.lines.iter().rev().find(|it| it.words.start <= at);
        let down = place.at.y + line.expect("a line").baseline;
        (down * scale + 0.51).floor() as i32
    })
}

fn long(words: u32) -> String {
    (0..words).map(|at| format!("word{at} ")).collect()
}

#[test]
fn a_line_inside_a_row_taller_than_many_screens_holds_through_widths_and_a_late_picture() {
    let mut tall = line(1, 50.0);
    tall.blocks = vec![
        (0, Block::Box(50.0)),
        (1, Block::Words(long(3000))),
        (2, Block::Box(30.0)),
    ];
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let around = Around {
            scale,
            width: (400.0 * scale) as u32,
            height: (300.0 * scale) as u32,
            ..AROUND
        };
        let mut screen = shown_in(
            around,
            vec![line(0, 40.0), tall.clone(), line(2, 40.0)],
            plain,
        );
        screen.wheel(-2511.0 * scale);
        // The letter at the start of the first line in sight.
        let first = (0..long(3000).len())
            .step_by(4)
            .find(|at| letter(&screen, "1/1", *at) > 4)
            .expect("one in sight");
        let stood = letter(&screen, "1/1", first);
        assert!(stood < (22.0 * scale) as i32);
        for width in [390, 250, 301, 222, 400] {
            screen.around(|around| around.width = (width as f32 * scale) as u32);
            assert_eq!(
                letter(&screen, "1/1", first),
                stood,
                "{width} wide at {scale}"
            );
        }
        screen.change(|made| made.change(1, |line| line.blocks[0].1 = Block::Box(333.3)));
        assert_eq!(
            letter(&screen, "1/1", first),
            stood,
            "a picture came above it"
        );
        screen.change(|made| made.change(0, |line| line.blocks[0].1 = Block::Box(7.7)));
        assert_eq!(letter(&screen, "1/1", first), stood);
    }
}

#[test]
fn a_line_of_code_holds_through_widths_and_what_comes_above_it() {
    let said: String = (0..400).map(|at| format!("{at} {}\n", long(12))).collect();
    let mut tall = line(1, 50.0);
    tall.blocks.push((1, Block::Code(said.clone())));
    let mut screen = shown(vec![line(0, 40.0), tall, line(2, 40.0)], plain);
    screen.wheel(-5003.0);
    // Where a letter's line starts, by what would be washed behind it.
    let stands = |screen: &Screen, at: usize| {
        screen.ui(|ui| {
            let places = ui.level(Time::ZERO);
            let place = places.places.iter().find(|it| it.node.name() == "1/1");
            let place = place.expect("it is in place");
            let Is::Slot(kept) = &place.node.is else {
                panic!("no code")
            };
            let mut kept = kept.borrow_mut();
            let reads = kept.reads().expect("it is read");
            let washes = reads.washes(&mut ui.shop.fonts, at..at + 1, 0.0..f32::MAX);
            (place.at.y + washes[0].y).round() as i32
        })
    };
    let first = (0..said.len())
        .step_by(3)
        .find(|at| stands(&screen, *at) >= 0)
        .expect("one in sight");
    let stood = stands(&screen, first);
    assert!(stood < 20);
    for width in [390, 250, 301, 222, 400] {
        screen.around(|around| around.width = width);
        assert_eq!(stands(&screen, first), stood, "{width} wide");
    }
    screen.change(|made| made.change(1, |line| line.blocks[0].1 = Block::Box(333.0)));
    assert_eq!(stands(&screen, first), stood, "a picture came above it");
}

#[test]
fn a_follower_who_is_selecting_words_keeps_them_under_the_pointer() {
    let said = |id: u32| Line {
        blocks: vec![(0, Block::Words(format!("said {id}")))],
        ..line(id, 0.0)
    };
    let screen = shown((0..50).map(said).collect(), chat);
    screen.change(|made| made.selects = true);
    let (from, stood) = (screen.top("46/0") as f32 + 8.0, screen.row(46));
    screen.pointer(from, 0.5, Input::Down);
    let to = point(30.0, screen.top("47/0") as f32 + 8.0);
    screen.turns.input(Input::Moved(to), screen.now);
    screen.push(many(50..53, 20.0));
    assert_eq!(screen.row(46), stood);
    assert!(!screen.told().at_end);
    screen.pointer(to.y, to.x, Input::Up);
    screen.push(many(53..54, 20.0));
    assert_eq!(screen.row(46), stood, "nor once they are selected");
}

#[test]
fn words_are_copied_from_every_row_between_two_however_far_apart() {
    let said = |id: u32| Line {
        blocks: vec![(0, Block::Words(format!("said {id}")))],
        ..line(id, 0.0)
    };
    let mut screen = shown((0..300).map(said).collect(), |list| list);
    screen.change(|made| made.selects = true);
    let y = screen.top("2/0") as f32 + 8.0;
    screen.pointer(y, 0.5, Input::Down);
    screen.pointer(y, 0.5, Input::Up);
    screen.go(to(280, Spot::Line(0.0), false));
    assert!(screen.try_top("100/0").is_none());
    let press = Press {
        at: point(380.0, screen.top("280/0") as f32 + 8.0),
        button: Button::Main,
        clicks: 1,
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    };
    screen.turns.input(Input::Down(press), screen.now);
    screen.turns.input(Input::Up(press), screen.now);
    let stood = screen.row(280);
    let copied = screen.ui(|ui| ui.picked_words()).expect("words");
    let lines: Vec<_> = copied.lines().filter(|it| !it.is_empty()).collect();
    let wants: Vec<_> = (2..281).map(|id| format!("said {id}")).collect();
    assert_eq!(lines, wants);
    assert_eq!(screen.row(280), stood);
    assert!(screen.names().len() < 40, "only for as long as it copies");
}

#[test]
fn tab_reaches_a_button_many_screens_down_the_same_row() {
    let mut lines = folds(0, false, 3);
    lines[1].folded = Some((false, 700.0));
    lines[1].blocks = (0..200).map(|at| (at, Block::Box(40.0))).collect();
    let mut screen = shown(lines, plain);
    screen.key(Key::Tab);
    screen.key(Key::Tab);
    let top = screen.top("fold 1");
    assert!((0..=280).contains(&top), "{top}");
    screen.key(Key::Enter);
    assert!(screen.try_top("1/work").is_some(), "it has the keyboard");
}

#[test]
fn only_what_shows_of_a_tall_row_is_put_in_place() {
    let mut tall = line(1, 0.0);
    tall.blocks = (0..5000).map(|at| (at, Block::Box(20.0))).collect();
    let mut screen = shown(vec![line(0, 40.0), tall, line(2, 40.0)], plain);
    screen.wheel(-50_000.0);
    let places = screen.ui(|ui| ui.level(Time::ZERO).places.len());
    assert!(places < 80, "{places} of 5,000");
    assert!(screen.try_top("1/2498").is_some());
}

#[test]
fn the_room_around_it_changing_leaves_the_line_and_follows_the_end() {
    let mut screen = shown(many(0..60, 20.0), chat);
    screen.change(|made| made.under = 80.0);
    assert_eq!(screen.row(59), 200, "the composer grew under a follower");
    screen.wheel(400.0);
    let stood = screen.row(40);
    screen.change(|made| made.under = 10.0);
    assert_eq!(screen.row(40), stood);
    screen.change(|made| made.above = 37.0);
    assert_eq!(screen.row(40), stood, "a notice came in over it");
    screen.change(|made| made.above = 0.0);
    assert_eq!(screen.row(40), stood);
    screen.key(Key::Home);
    screen.change(|made| made.above = 37.0);
    assert_eq!(screen.row(0), 37, "but it covers no first line");
}

#[test]
fn what_comes_in_under_a_list_that_lifts_takes_the_line_read_with_it() {
    let mut screen = shown(many(0..60, 20.0), |list| chat(list).lifts());
    screen.wheel(400.0);
    let stood = screen.row(40);
    screen.change(|made| made.under = 80.0);
    assert_eq!(screen.row(40), stood - 80);
    screen.change(|made| made.under = 0.0);
    assert_eq!(screen.row(40), stood);
}

#[test]
fn a_list_lifts_once_a_finger_let_it_go_too() {
    let mut screen = shown(many(0..60, 20.0), |list| chat(list).lifts());
    let finger = |screen: &Screen, how, y| {
        let at = point(50.0, y);
        let when = screen.now;
        let touch = Touch { at, when, how };
        screen.turns.input(Input::Touch(touch), screen.now);
    };
    finger(&screen, Touching::Down, 50.0);
    for y in [70.0, 160.0, 250.0] {
        screen.pass(100);
        finger(&screen, Touching::Moved, y);
    }
    screen.pass(400);
    finger(&screen, Touching::Up, 250.0);
    screen.pass(2000);
    let stood = screen.row(50);
    screen.change(|made| made.under = 80.0);
    assert_eq!(screen.row(50), stood - 80);
}

#[test]
fn what_comes_in_over_a_list_that_may_be_covered_moves_nothing_at_its_start_either() {
    let mut screen = shown(many(0..60, 20.0), |list| list.covered());
    screen.change(|made| made.above = 37.0);
    assert_eq!(screen.row(3), 60);
    screen.wheel(37.0);
    assert_eq!(screen.row(0), 37, "a reader can go up to what it covers");
    screen.wheel(-37.0);
    screen.change(|made| made.above = 0.0);
    assert_eq!(screen.row(0), 0);
}

#[test]
fn rows_that_come_between_those_in_sight_move_the_smaller_side_of_a_chat() {
    let mut screen = shown(many(0..60, 20.0), chat);
    // The view is 300 high: rows 40 to 54.
    screen.wheel(100.0);
    let come = |id: u32, before: u32| {
        screen.change(move |made| {
            let mut lines = made.lines().iter();
            let to = lines.position(|line| line.id == before).expect("a row");
            made.lines().insert(to, Rc::new(line(id, 50.0)));
        });
    };
    let first = screen.row(43);
    come(100, 43);
    assert_eq!(screen.row(43), first, "most of what is read is under it");
    let last = screen.row(45);
    come(101, 50);
    assert_eq!(screen.row(45), last, "and now over it");
}

#[test]
fn a_reader_at_the_start_sees_what_comes_first_where_the_list_is_read_from_there() {
    fn from_start(list: List<Do, Rc<Line>>) -> List<Do, Rc<Line>> {
        list.from_start().tells(told)
    }
    let mut screen = shown(many(0..50, 20.0), from_start);
    screen.put_first(many(100..101, 20.0));
    assert_eq!(screen.row(100), 0);
    assert_eq!(screen.row(0), 20);
    screen.wheel(-7.0);
    let stood = screen.row(1);
    screen.put_first(many(101..102, 20.0));
    assert_eq!(screen.row(1), stood, "one who went down stays put");

    let mut lines = many(0..50, 20.0);
    lines[0].notice = true;
    let mut screen = shown(lines, from_start);
    let grows = |screen: &mut Screen, height: f32| {
        screen
            .change(move |made| made.change(0, |line| line.blocks = vec![(0, Block::Box(height))]));
    };
    grows(&mut screen, 60.0);
    assert_eq!([screen.row(0), screen.row(1)], [0, 60]);
    screen.wheel(-70.0);
    let stood = screen.row(3);
    grows(&mut screen, 90.0);
    assert_eq!(screen.row(3), stood, "nor does a notice move them");
}

// Pressing what opens and closes.

fn folds(at: u32, open: bool, count: u32) -> Vec<Line> {
    let mut lines = many(0..count, 40.0);
    lines[at as usize].folded = Some((open, 700.0));
    lines
}

#[test]
fn what_is_pressed_stays_under_the_pointer_as_it_opens_and_closes() {
    let way_back = |screen: &Screen| {
        screen.ui(|ui| {
            let places = &ui.level(Time::ZERO).places;
            places.iter().any(|it| it.node.style.over_more)
        })
    };
    let mut screen = shown(folds(27, false, 30), chat);
    let stood = screen.top("fold 27");
    screen.press("fold 27");
    assert_eq!(screen.top("fold 27"), stood, "though they followed the end");
    assert!(!screen.told().at_end);
    screen.push(many(30..33, 40.0));
    screen.pass(1000);
    assert_eq!(screen.top("fold 27"), stood);
    screen.press("fold 27");
    assert_eq!(screen.top("fold 27"), stood);

    // Closed at the end, it leaves room under the last row, until they move.
    let mut screen = shown(folds(27, true, 30), chat);
    screen.wheel(600.0);
    let stood = screen.top("fold 27");
    assert!(stood > 0 && stood < 200, "{stood}");
    screen.press("fold 27");
    assert_eq!(screen.top("fold 27"), stood);
    assert!(screen.row(29) < 200);
    assert!(!way_back(&screen), "nothing is below");
    screen.push(many(30..31, 40.0));
    assert_eq!(screen.top("fold 27"), stood, "which what comes next fills");
    screen.wheel(-50.0);
    assert_eq!(
        screen.top("fold 27"),
        stood,
        "and they cannot make more of it"
    );
    screen.wheel(50.0);
    assert_eq!(screen.top("fold 27"), stood + 50);
    screen.push(many(31..60, 40.0));
    assert!(screen.told().at_end || screen.top("fold 27") == stood + 50);
    screen.wheel(100.0);
    assert!(way_back(&screen));
}

#[test]
fn what_is_pressed_stays_while_what_it_was_pressed_for_comes_in() {
    let mut screen = shown(folds(1, false, 4), chat);
    screen.change(|made| made.change(1, |line| line.folded = Some((false, 0.0))));
    let stood = screen.top("fold 1");
    screen.press("fold 1");
    screen.change(|made| {
        let work = many(100..160, 40.0).into_iter().map(Rc::new);
        made.lines().splice(2..2, work);
    });
    screen.pass(1000);
    assert_eq!(screen.top("fold 1"), stood, "it showed the end too");
    assert!(!screen.told().at_end);
}

#[test]
fn what_is_pressed_stays_when_the_answer_comes_a_while_later() {
    let mut screen = shown(folds(2, false, 40), chat);
    screen.change(|made| made.late = true);
    screen.wheel(4000.0);
    let stood = screen.top("fold 2");
    screen.press("fold 2");
    screen.pass(200);
    screen.change(|made| {
        let at = made.lines.iter().position(|line| line.id == 2).unwrap();
        made.change(2, |line| line.folded = Some((true, 0.0)));
        let work = many(100..103, 40.0).into_iter().map(Rc::new);
        made.lines().splice(at + 1..at + 1, work);
    });
    screen.pass(1000);
    assert_eq!(screen.top("fold 2"), stood);
}

#[test]
fn what_all_fits_once_it_is_closed_stands_from_the_top() {
    let mut screen = shown(folds(3, true, 5), chat);
    screen.wheel(520.0);
    assert!(screen.row(1) < 0);
    screen.press("fold 3");
    assert_eq!(screen.row(0), 0);
    screen.press("fold 3");
    screen.press("fold 3");
    assert_eq!(screen.row(0), 0);
}

#[test]
fn a_press_can_hold_another_row_until_the_reader_moves() {
    let mut lines = many(0..60, 20.0);
    lines[30].folded = Some((false, 0.0));
    lines[30].holds = Some(29);
    let mut screen = shown(lines, plain);
    screen.go(to(25, Spot::Line(0.0), false));
    let stood = screen.row(29);
    screen.press("fold 30");
    assert_eq!(screen.row(29), stood);
    // What was asked for comes later, more than once.
    for lines in [100..110, 200..220] {
        screen.pass(3000);
        let new = many(lines, 20.0).into_iter().map(Rc::new);
        let new: Vec<_> = new.collect();
        screen.change(move |made| {
            let gap = made.lines.iter().position(|line| line.id == 30);
            let gap = gap.expect("it is there");
            made.lines().splice(gap..gap, new);
        });
        assert_eq!(screen.row(29), stood);
    }
    screen.wheel(-60.0);
    assert_eq!(screen.row(29), stood - 60);
}

#[test]
fn a_press_that_changes_nothing_there_does_not_stop_a_follower() {
    let mut screen = shown(folds(49, false, 50), chat);
    // Its press does nothing to any row, and then the row grows by itself.
    let at = screen.top("fold 49") as f32 + 5.0;
    screen.pointer(at, 50.0, Input::Down);
    screen.pointer(5.0, 50.0, Input::Up);
    screen.change(|made| made.change(49, |line| line.blocks[0].1 = Block::Box(200.0)));
    assert_eq!(screen.top("fold 49"), 280);
    screen.pass(10);
}

// Going somewhere.

fn to(row: u32, at: Spot, glides: bool) -> To {
    To::Row {
        row: RowId::of(row),
        at,
        glides,
    }
}

#[test]
fn a_glide_ends_where_it_was_going_whatever_the_rows_on_the_way_measure() {
    let lines = (0..300).map(|id| line(id, 10.0 + (id % 13) as f32 * 11.0));
    let mut screen = shown(lines.collect(), chat);
    let from = screen.row(299);
    screen.go(to(285, Spot::Line(58.0), true));
    screen.pass(16);
    let on_the_way = screen.row(299);
    assert!(on_the_way > from, "it moves");
    screen.pass(150);
    // What it passes grows meanwhile, and a page lands above.
    screen.change(|made| made.change(290, |line| line.blocks[0].1 = Block::Box(400.0)));
    screen.put_first(many(1000..1040, 25.0));
    screen.pass(400);
    assert_eq!(screen.row(285), 58);
    assert_eq!(screen.turns.wants().frame, None, "and it rests");
    assert!(screen.told().went && !screen.told().by_reader);
    screen.wheel(1.0);
    assert!(screen.told().by_reader);
    // Far off it is cut to.
    screen.go(to(20, Spot::Line(0.0), true));
    assert_eq!(screen.row(20), 0);
}

#[test]
fn a_reader_who_moves_ends_a_glide_and_gives_up_a_row_that_is_not_there_yet() {
    let mut screen = shown(many(0..100, 20.0), chat);
    screen.go(to(60, Spot::Line(0.0), true));
    screen.pass(60);
    screen.scroll(-3.0, Scrolling::Wheel);
    let stood = screen.row(80);
    screen.pass(1000);
    assert_eq!(screen.row(80), stood);

    screen.go(to(500, Spot::Line(0.0), false));
    assert_eq!(screen.row(80), stood, "it waits for the row");
    screen.push(many(500..540, 20.0));
    assert_eq!(screen.row(500), 0);
    screen.go(to(900, Spot::Line(0.0), false));
    screen.wheel(100.0);
    let stood = screen.row(500);
    screen.push(many(900..940, 20.0));
    assert_eq!(screen.row(500), stood);
}

#[test]
fn a_row_comes_a_third_of_the_way_down_or_only_as_far_as_it_must() {
    let mut screen = shown(many(0..100, 20.0), plain);
    screen.go(to(50, Spot::Third, false));
    assert_eq!(screen.row(50), 100);
    screen.go(to(52, Spot::Near, false));
    assert_eq!(screen.row(50), 100, "it is in sight");
    screen.go(to(61, Spot::Near, false));
    assert_eq!(screen.row(61), 280);
    screen.go(to(40, Spot::Near, false));
    assert_eq!(screen.row(40), 0);
    screen.go(to(99, Spot::Third, false));
    assert_eq!(screen.row(99), 280, "no further than the end");
}

#[test]
fn a_file_opens_on_the_line_named_or_where_it_was_left() {
    fn named(list: List<Do, Rc<Line>>) -> List<Do, Rc<Line>> {
        list.starts(|_| to(1500, Spot::Third, false))
    }
    fn left(list: List<Do, Rc<Line>>) -> List<Do, Rc<Line>> {
        list.starts(|_| to(900, Spot::Line(-7.0), false))
    }
    assert_eq!(shown(many(0..2000, 18.0), named).row(1500), 100);
    let screen = shown(many(0..2000, 18.0), left);
    assert_eq!(screen.row(900), -7);
    // The words arrive after the file does.
    let screen = shown(Vec::new(), named);
    screen.push(many(0..2000, 18.0));
    assert_eq!(screen.row(1500), 100);
}

// Keys, the pad and the bar.

#[test]
fn paging_keeps_a_little_of_the_page_before_and_counts_as_the_readers_move() {
    let mut screen = shown(many(0..100, 20.0), chat);
    screen.key(Key::PageUp);
    assert_eq!(screen.row(86), 20 + 260);
    assert!(!screen.told().at_end);
    screen.push(many(100..101, 20.0));
    assert_eq!(screen.row(86), 280);
    // Two on top of each other go as far as two.
    screen.key_with(Key::PageUp, Modifiers::default());
    screen.pass(30);
    screen.key(Key::PageUp);
    assert_eq!(screen.row(60), 280 - 520 + 520);
    screen.key(Key::End);
    assert_eq!(screen.row(100), 280);
    assert!(screen.told().at_end);
}

#[test]
fn past_an_end_the_list_follows_fingers_with_resistance_and_springs_back() {
    let mut screen = shown(many(0..50, 20.0), plain);
    screen.scroll(100.0, Scrolling::Fingers);
    let pulled = screen.row(0);
    assert!(pulled > 20 && pulled < 60, "{pulled}");
    screen.scroll(-100.0, Scrolling::Fingers);
    assert_eq!(screen.row(0), 0, "and back with them");
    screen.scroll(100.0, Scrolling::Fingers);
    screen.scroll(0.0, Scrolling::Lifted);
    assert_eq!(screen.row(0), pulled, "from where they let go");
    screen.pass(80);
    assert!(screen.row(0) < pulled);
    screen.pass(1500);
    assert_eq!(screen.row(0), 0);
    assert_eq!(screen.turns.wants().frame, None);

    // Fingers that come back while it springs take it where it is.
    screen.scroll(100.0, Scrolling::Fingers);
    screen.scroll(0.0, Scrolling::Lifted);
    screen.pass(80);
    let caught = screen.row(0);
    screen.scroll(1.0, Scrolling::Fingers);
    assert!((caught..caught + 3).contains(&screen.row(0)));
    screen.scroll(0.0, Scrolling::Lifted);
    screen.pass(1500);

    // A coast into the end bounces once, and what is left of it does nothing,
    // for as long as it goes on.
    screen.scroll(-30.0, Scrolling::Fingers);
    screen.scroll(0.0, Scrolling::Lifted);
    screen.now += 8 * MS;
    screen.scroll(60.0, Scrolling::Momentum);
    screen.pass(40);
    let out = screen.row(0);
    assert!(out > 0, "{out}");
    screen.scroll(200.0, Scrolling::Momentum);
    assert_eq!(screen.row(0), out);
    screen.pass(1500);
    assert_eq!(screen.row(0), 0);
    screen.scroll(60.0, Scrolling::Momentum);
    screen.pass(40);
    assert_eq!(screen.row(0), 0);

    screen.wheel(500.0);
    assert_eq!(screen.row(0), 0, "a wheel stops at the edge");

    // Where a bounce is short neither the longest pull nor the fastest coast
    // shows more than a tenth of the view.
    let around = Around {
        bounce: Bounce::Short,
        ..AROUND
    };
    let mut screen = shown_in(around, many(0..50, 20.0), plain);
    screen.scroll(5000.0, Scrolling::Fingers);
    assert!((20..=30).contains(&screen.row(0)));
    screen.scroll(-5100.0, Scrolling::Fingers);
    screen.scroll(0.0, Scrolling::Lifted);
    screen.now += 8 * MS;
    screen.scroll(5000.0, Scrolling::Momentum);
    screen.pass(45);
    assert!((20..=30).contains(&screen.row(0)));
}

#[test]
fn dragging_the_bar_reaches_both_ends_whatever_the_rows_measure() {
    let lines = (0..3000).map(|id| line(id, 3.0 + (id % 41) as f32 * 10.0));
    let mut screen = shown_in(
        Around {
            scroll_bars: ScrollBars::Always,
            ..AROUND
        },
        lines.collect(),
        plain,
    );
    let grip = screen.bar().expect("it always shows")[0] + 5.0;
    screen.pointer(grip, 394.0, Input::Down);
    for y in (0..=290).step_by(10) {
        screen
            .turns
            .input(Input::Moved(point(700.0, grip + y as f32)), screen.now);
        let [top, _] = screen.bar().expect("it always shows");
        assert!((top - grip - y as f32 + 5.0).abs() < 1.5 || top > 270.0);
    }
    assert_eq!(screen.row(2999), 300 - (3 + (2999 % 41) * 10));
    let stood = screen.row(2999);
    screen.push(many(5000..5001, 20.0));
    assert_eq!(screen.row(2999), stood, "held, it still leaves the line");
    screen
        .turns
        .input(Input::Moved(point(390.0, -50.0)), screen.now);
    assert_eq!(screen.row(0), 0);
    screen.pointer(-50.0, 390.0, Input::Up);
    screen.pointer(250.0, 394.0, Input::Down);
    screen.pointer(250.0, 394.0, Input::Up);
    screen.pass(400);
    assert_eq!(screen.row(6), 168 - 260, "a press beside it turns a page");
}

/// A bar that takes room takes it from the start, however much there is to
/// show, so no layout can go round between two widths.
#[test]
fn a_bar_that_takes_room_narrows_the_rows_whether_or_not_there_is_more_to_show() {
    let around = Around {
        scroll_bars: ScrollBars::Always,
        ..AROUND
    };
    let said = Block::Words(long(14));
    for count in 1..40 {
        let mut lines = many(0..count, 0.0);
        lines
            .iter_mut()
            .for_each(|line| line.blocks[0].1 = said.clone());
        let screen = shown_in(around, lines, plain);
        assert_eq!(screen.row(0), 0);
        let wide = screen.ui(|ui| {
            let seen = ui.all_seen();
            let row = seen.iter().find(|it| it.name == "0/0");
            row.expect("the first").at.width
        });
        assert_eq!(wide, 388.0, "{count} rows");
    }
}

#[test]
fn a_bar_that_floats_shows_while_it_scrolls_and_leaves_the_rows_their_width() {
    let mut screen = shown(many(0..100, 20.0), plain);
    assert_eq!(screen.bar(), None);
    screen.scroll(-100.0, Scrolling::Wheel);
    assert!(screen.bar().is_some());
    screen.pass(2000);
    assert_eq!(screen.bar(), None);
    assert_eq!(screen.turns.wants().frame, None);

    screen.pointer(150.0, 394.0, |at| Input::Moved(at.at));
    screen.pass(2000);
    assert!(
        screen.bar().is_some(),
        "for as long as the pointer is there"
    );
    screen.pointer(150.0, 200.0, |at| Input::Moved(at.at));
    assert_eq!(screen.bar(), None);
}

// Heads that stay.

fn review(list: List<Do, Rc<Line>>) -> List<Do, Rc<Line>> {
    list.heads(|line| line.head)
        .tells(told)
        .keys(|press| (press.key == Key::Down).then_some(Do::Key(press.key)))
        .picks(
            |Pick {
                 from, to, dragged, ..
             }| {
                let line = !from.head && !to.head;
                line.then_some(Do::Picked(from.id, to.id, dragged))
            },
        )
}

#[test]
fn a_key_a_button_in_a_list_has_no_use_for_is_the_lists_and_return_after_it_too() {
    let mut lines = many(0..5, 20.0);
    lines[1].folded = Some((false, 40.0));
    let mut screen = shown(lines, |list| {
        list.keys(|press| match press.key {
            Key::Down | Key::Enter => Some(Do::Key(press.key)),
            _ => None,
        })
    });
    let open = |screen: &Screen| screen.made(|made| made.lines[1].folded.unwrap().0);
    // The list, then the button in it.
    screen.key(Key::Tab);
    screen.key(Key::Tab);
    screen.key(Key::Enter);
    assert!(open(&screen), "it is the button's");
    screen.key(Key::Down);
    screen.key(Key::Enter);
    assert!(open(&screen), "and now the list's");
    let keys = screen.made(|made| made.keys.clone());
    assert_eq!(keys, [Key::Down, Key::Enter]);
}

/// Files of so many lines, each under its head: 100, 101… then 200, 201….
fn files(lines: &[u32]) -> Vec<Line> {
    let mut all = Vec::new();
    for (file, lines) in (1..).zip(lines) {
        let mut head = line(file * 100, 36.0);
        head.head = true;
        all.push(head);
        all.extend(many(file * 100 + 1..file * 100 + 1 + lines, 20.0));
    }
    all
}

#[test]
fn a_head_stays_until_the_next_pushes_it_off_and_takes_what_is_pressed_there() {
    let mut screen = shown(files(&[30, 30, 30]), review);
    screen.wheel(-40.0);
    assert_eq!((screen.row(100), screen.row(101)), (0, -4));
    screen.wheel(-576.0);
    // The next head is 20 down, so this one is pushed 16 off.
    assert_eq!((screen.row(100), screen.row(200)), (-16, 20));
    screen.wheel(-20.0);
    assert_eq!(screen.row(200), 0);
    screen.wheel(-30.0);
    let over = screen.ui(|ui| ui.seen_at(point(50.0, 30.0)));
    assert_eq!(over[0].name, "200/0", "not the line that is under it");
    assert_eq!(screen.told().row, Some(202), "which is not what is read");
}

#[test]
fn a_file_folded_from_inside_leaves_its_head_at_the_top() {
    let mut screen = shown(files(&[30, 30, 30]), review);
    screen.wheel(-36.0 - 600.0 - 300.0);
    assert_eq!(screen.row(200), 0);
    let gone = |made: &mut Made| made.lines().retain(|line| line.id <= 200 || line.id >= 300);
    screen.change(gone);
    assert_eq!((screen.row(200), screen.row(300)), (0, 36));
}

#[test]
fn a_reader_on_a_file_still_loading_stays_on_it_as_the_lines_come() {
    // Each has only a row that says it is being read.
    let mut screen = shown(files(&[1, 1, 1, 1, 1, 1, 1, 1, 1, 1]), review);
    screen.wheel(-60.0);
    assert_eq!((screen.row(200), screen.row(201)), (0, 32));
    screen.change(|made| {
        let lines = files(&[31, 31, 1, 1, 1, 1, 1, 1, 1, 1]).into_iter();
        // The rows of lines are others than the ones that stood in for them.
        let other = lines.map(|mut line| {
            if line.id < 300 && !line.head {
                line.id += 10_000;
            }
            Rc::new(line)
        });
        *made.lines() = other.collect();
    });
    assert_eq!((screen.row(200), screen.row(10_201)), (0, 36));
}

#[test]
fn lines_opened_leave_the_code_they_were_opened_from() {
    let mut screen = shown(files(&[60]), review);
    screen.wheel(-200.0);
    let stood = screen.row(115);
    screen.go(To::Stay(RowId::of(115)));
    screen.change(|made| {
        let more = many(5000..5020, 20.0).into_iter().map(Rc::new);
        made.lines().splice(15..15, more);
    });
    assert_eq!(screen.row(115), stood);
    assert_eq!(screen.row(5019), stood - 20);
}

#[test]
fn code_in_a_row_leaves_the_press_to_the_list() {
    let mut lines = files(&[3]);
    lines[1].blocks = vec![(0, Block::Code("let x = 1;".to_owned()))];
    let screen = shown(lines, review);
    screen.pointer(50.0, 45.0, Input::Down);
    screen.pointer(50.0, 45.0, Input::Up);
    screen.turns.frame(screen.now);
    assert_eq!(screen.made(|made| made.picked.clone()), [(101, 101, false)]);
}

#[test]
fn a_drag_picks_every_row_on_its_way_and_runs_the_list_at_an_edge() {
    let mut screen = shown(files(&[30, 30]), review);
    screen.pointer(60.0, 50.0, Input::Down);
    screen.pointer(60.0, 50.0, Input::Up);
    screen.turns.frame(screen.now);
    assert_eq!(screen.made(|made| made.picked.clone()), [(102, 102, false)]);
    screen.pointer(60.0, 50.0, Input::Down);
    screen
        .turns
        .input(Input::Moved(point(50.0, 120.0)), screen.now);
    let picked = screen.made(|made| made.picked[1..].to_vec());
    assert_eq!(
        picked,
        [
            (102, 102, true),
            (102, 103, true),
            (102, 104, true),
            (102, 105, true)
        ]
    );
    screen
        .turns
        .input(Input::Moved(point(50.0, 298.0)), screen.now);
    let stood = screen.row(110);
    screen.pass(200);
    assert!(screen.row(110) < stood - 100, "it runs");
    let reached = screen.made(|made| made.picked.last().copied());
    assert!(reached.is_some_and(|(_, to, _)| to > 120), "{reached:?}");
    screen
        .turns
        .input(Input::Moved(point(50.0, 150.0)), screen.now);
    let stood = screen.row(120);
    screen.pass(500);
    assert_eq!(screen.row(120), stood);
    screen.pointer(150.0, 50.0, Input::Up);
    screen.key_with(Key::Down, Modifiers::default());
    assert_eq!(
        screen.made(|made| made.keys.len()),
        1,
        "it has the keyboard"
    );
}

#[test]
fn beside_words_that_are_selected_only_what_is_aside_from_them_picks_rows() {
    let words = (0..9).map(|id| Line {
        blocks: vec![(0, Block::Numbered(format!("line {id}")))],
        ..line(id, 0.0)
    });
    let screen = shown(words.collect(), review);
    screen.change(|made| made.selects = true);
    let drag = |x: f32| {
        screen.pointer(screen.row(2) as f32 + 5.0, x, Input::Down);
        let to = point(x, screen.row(3) as f32 + 5.0);
        screen.turns.input(Input::Moved(to), screen.now);
        screen.pointer(to.y, x, Input::Up);
    };
    drag(200.0);
    assert_eq!(screen.made(|made| made.picked.len()), 0);
    assert!(screen.ui(|ui| ui.picked_words()).is_some());
    drag(10.0);
    assert_eq!(
        screen.made(|made| made.picked.clone()),
        [(2, 2, true), (2, 3, true)]
    );
    assert_eq!(screen.ui(|ui| ui.picked_words()), None);
}

#[test]
fn the_arrows_go_on_from_a_row_pressed_to_the_next_that_can_be() {
    let mut lines = many(0..60, 20.0);
    for at in [3, 7, 40] {
        lines[at].folded = Some((false, 0.0));
    }
    let mut screen = shown(lines, |list| list.steps());
    let at = |screen: &Screen| screen.ui(|ui| ui.focused());
    let button = |screen: &Screen, name: &str| screen.ui(|ui| ui.named(name).map(|it| it.id));
    screen.press("fold 3");
    assert_eq!(at(&screen), button(&screen, "fold 3").ok());
    screen.key(Key::Down);
    screen.key(Key::Down);
    assert_eq!(at(&screen), button(&screen, "fold 40").ok(), "in sight");
    screen.key(Key::Down);
    assert_eq!(at(&screen), button(&screen, "fold 40").ok(), "the last");
    screen.key(Key::Up);
    screen.key(Key::Escape);
    assert_eq!(at(&screen), None);
}

#[test]
fn left_goes_to_the_row_that_one_is_under() {
    let mut lines = many(0..60, 20.0);
    for at in [3, 7, 8, 40] {
        lines[at].folded = Some((false, 0.0));
    }
    let mut screen = shown(lines, |list| {
        list.steps().under(|line| usize::from(line.id % 10 != 3))
    });
    let at = |screen: &Screen| screen.ui(|ui| ui.focused());
    let button = |screen: &Screen, name: &str| screen.ui(|ui| ui.named(name).map(|it| it.id));
    screen.press("fold 8");
    screen.key(Key::Left);
    assert_eq!(at(&screen), button(&screen, "fold 3").ok());
    screen.key(Key::Left);
    assert_eq!(at(&screen), button(&screen, "fold 3").ok(), "under none");
}

// Rows as elements.

/// Counts the presses on it.
struct Pad;
struct Pressed(u32);

impl Filling<Do> for Pad {
    type Kept = Pressed;
    fn make(&self) -> Pressed {
        Pressed(0)
    }
    fn update(&self, _: &mut Pressed) {}
}

impl Kept<Do> for Pressed {
    fn widths(&mut self, _: &mut crate::layout::Shop) -> (f32, f32) {
        (10.0, 80.0)
    }
    fn height(&mut self, _: &mut crate::layout::Shop, _: f32) -> f32 {
        20.0
    }
    fn paint(
        &mut self,
        _: &mut crate::layout::Shop,
        _: crate::geom::Rect,
        _: &mut crate::brush::Brush,
    ) {
    }
    fn input(&mut self, input: &Input, _: crate::geom::Rect, _: Time) -> Came<Do> {
        if matches!(input, Input::Down(_) | Input::Key(_)) {
            self.0 += 1;
        }
        Came::default()
    }
    fn takes_scroll(&self, _: crate::geom::Point) -> bool {
        false
    }
    fn takes_keys(&self) -> bool {
        true
    }
    fn takes_key(&self, press: &KeyPress) -> bool {
        press.key == Key::Space
    }
    fn said(&self) -> String {
        format!("pressed {}", self.0)
    }
}

#[test]
fn what_is_kept_in_a_row_is_its_own_and_is_there_when_it_is_come_back_to() {
    fn pads(rows: List<Do, Rc<Line>>) -> List<Do, Rc<Line>> {
        drop(rows);
        let lines: Vec<_> = many(0..400, 20.0).into_iter().map(Rc::new).collect();
        list("pads", Rc::new(lines), row_id, |line| {
            row([slot("pad", Pad), view(line)])
        })
        .pages()
        .about(20.0)
    }
    let mut screen = shown(Vec::new(), pads);
    let at = |screen: &Screen, said: &str| {
        screen.ui(|ui| {
            let seen = ui.all_seen();
            let seen = seen.into_iter().filter(|it| it.name == said);
            seen.map(|it| it.at.y.round() as i32).collect::<Vec<_>>()
        })
    };
    screen.pointer(50.0, 20.0, Input::Down);
    screen.pointer(50.0, 20.0, Input::Up);
    assert_eq!(at(&screen, "pressed 1"), [40]);
    screen.wheel(-2000.0);
    // The keyboard is in it: it stays in place, out of sight, and hears keys.
    assert_eq!(at(&screen, "pressed 1"), [40 - 2000]);
    screen.key(Key::Space);
    assert_eq!(at(&screen, "pressed 2"), [40 - 2000]);
    // Without the keyboard it is let go of, but not what it kept.
    screen.pointer(50.0, 20.0, Input::Down);
    screen.pointer(50.0, 20.0, Input::Up);
    assert!(at(&screen, "pressed 2").is_empty());
    assert_eq!(at(&screen, "pressed 1"), [40]);
    screen.key(Key::Home);
    assert_eq!(at(&screen, "pressed 2"), [40]);
    screen.wheel(-7000.0);
    assert!(at(&screen, "pressed 2").is_empty());
}

#[test]
fn a_screen_reader_and_tab_go_on_past_the_edge() {
    use crate::window::accesskit::{Action, ActionRequest, TreeId};
    let mut lines = many(0..60, 100.0);
    lines
        .iter_mut()
        .for_each(|line| line.folded = Some((false, 10.0)));
    let mut screen = shown(lines, plain);
    // Three rows of 120 show in 300; the next is told of as well.
    assert_eq!(
        screen.names(),
        ["row 0 v0", "row 1 v0", "row 2 v0", "row 3 v0"]
    );
    let find = |screen: &Screen, name: &str| {
        let told = screen.turns.access();
        let mut nodes = told.nodes.into_iter();
        let found = nodes.find(|(_, node)| node.label() == Some(name));
        found.unwrap_or_else(|| panic!("no {name:?}")).0
    };
    for next in 3..20 {
        let request = ActionRequest {
            action: Action::ScrollIntoView,
            target_tree: TreeId::ROOT,
            target_node: find(&screen, &format!("fold {next}")),
            data: None,
        };
        screen.turns.input(Input::Access(request), screen.now);
        let at = screen.top(&format!("fold {next}"));
        assert_eq!(at, 280, "it came into sight");
    }
    screen.key(Key::Tab);
    for _ in 0..30 {
        screen.key_with(Key::Tab, Modifiers::default());
    }
    let focused = screen.ui(|ui| {
        let focus = ui.focused().expect("something has the keyboard");
        let places = ui.level(Time::ZERO);
        let place = places.places.iter().find(|it| it.node.id == focus);
        place.expect("in place").node.name()
    });
    assert_eq!(focused, "fold 47", "the first in sight was fold 17");
}

#[test]
fn a_screen_reader_scrolls_a_screen_at_a_time_to_either_end() {
    use crate::window::accesskit::{Action, ActionRequest, Role, TreeId};
    let mut screen = shown(many(0..12, 100.0), plain);
    let list = |screen: &Screen| {
        let told = screen.turns.access();
        let mut nodes = told.nodes.into_iter();
        let is_list = |role: Role| role == Role::List;
        let found = nodes.find(|(_, node)| is_list(node.role()));
        found.expect("it is told of")
    };
    let turned = |screen: &mut Screen, action| {
        let mut times = 0;
        while list(screen).1.supports_action(action) {
            let request = ActionRequest {
                action,
                target_tree: TreeId::ROOT,
                target_node: list(screen).0,
                data: None,
            };
            screen.turns.input(Input::Access(request), screen.now);
            screen.pass(1000);
            times += 1;
            assert!(times < 20, "it gets to an end");
        }
        times
    };
    assert!(!list(&screen).1.supports_action(Action::ScrollUp));
    assert!(!screen.turns.wants().scrolled);
    let down = turned(&mut screen, Action::ScrollDown);
    assert!(down > 2);
    let (_, node) = list(&screen);
    assert_eq!(node.scroll_y(), node.scroll_y_max());
    assert!(screen.turns.wants().scrolled);
    assert_eq!(turned(&mut screen, Action::ScrollUp), down);
    assert_eq!(list(&screen).1.scroll_y(), Some(0.0));
}

#[test]
fn rows_between_two_are_put_in_place_for_as_long_as_they_are_asked_for() {
    let mut screen = shown(folds(0, false, 400), plain);
    let list = screen.ui(|ui| {
        let places = ui.level(Time::ZERO);
        let list = places
            .places
            .iter()
            .find(|it| matches!(it.node.is, Is::List(_)));
        list.expect("the list").node.id
    });
    let all = screen.ui(|ui| {
        ui.with_all_rows(list);
        ui.geometry
            .places
            .iter()
            .filter(|it| it.node.name().starts_with("row "))
            .count()
    });
    assert_eq!(all, 400);
    assert!(screen.names().len() < 12);
    screen.wheel(-30.0);
}

// Everything at once.

/// The same numbers for the same seed, on any machine.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(0x5851_F42D_4C95_7F2D)
            .wrapping_add(0x1405_7B7E_F767_814F);
        ((self.0 >> 33) % u64::from(sides)) as u32
    }

    fn line(&mut self, id: u32) -> Line {
        let blocks = 1 + self.roll(4);
        let mut line = line(id, 0.0);
        line.blocks = (0..blocks).map(|at| (at, self.block())).collect();
        if self.roll(4) == 0 {
            line.folded = Some((self.roll(2) == 0, self.height() * 4.0));
        }
        line
    }

    fn height(&mut self) -> f32 {
        5.0 + self.roll(900) as f32 / 7.0
    }

    fn block(&mut self) -> Block {
        match self.roll(5) {
            0 => Block::Words(long(1 + self.roll(300))),
            _ => Block::Box(self.height()),
        }
    }
}

/// A line of a block, and where it stands: what a reader's eye is on.
#[derive(Clone, Debug, PartialEq)]
struct Eye {
    name: String,
    word: Option<usize>,
    y: i32,
}

impl Screen {
    /// The first line in sight, told from the finished places alone.
    fn eye(&self) -> Option<Eye> {
        let scale = self.around.scale;
        let (name, words) = self.ui(|ui| {
            let places = ui.level(Time::ZERO);
            let view = places
                .places
                .iter()
                .find(|it| matches!(it.node.is, Is::List(_)))?;
            let view = view.at;
            let blocks = places.places.iter().filter(|it| it.node.kids.is_empty());
            let block = blocks
                .filter(|it| it.node.name().contains(['/', 'f']))
                .find(|it| ((it.at.bottom() - view.y) * scale).round() > 0.0)?;
            let word = match &block.node.is {
                Is::Words(said) => {
                    let lines = said.borrow_mut().lines(&mut ui.shop.fonts, block.at.width);
                    let mut lines = lines.lines.iter();
                    let line = lines.find(|line| block.at.y + line.bottom > view.y + 0.1)?;
                    Some(line.words.start)
                }
                _ => None,
            };
            Some((block.node.name(), word))
        })?;
        let y = match words {
            Some(word) => letter(self, &name, word),
            None => self.top(&name),
        };
        Some(Eye {
            name,
            word: words,
            y,
        })
    }

    /// Every row in sight is as tall as it should be, reads as it should,
    /// and there is no gap between any two.
    fn is_whole(&self, step: &str) {
        let scale = self.around.scale;
        let lines = self.made(|made| made.lines.clone());
        self.ui(|ui| {
            let places = ui.level(Time::ZERO);
            let view = places
                .places
                .iter()
                .find(|it| matches!(it.node.is, Is::List(_)));
            let view = view.expect("the list").at;
            let rows = places
                .places
                .iter()
                .filter(|it| it.node.name().starts_with("row "));
            let rows: Vec<_> = rows.collect();
            let px = |y: f32| (y * scale).round() as i32;
            for row in &rows {
                let name = row.node.name();
                let mut words = name.split([' ', 'v']).filter(|it| !it.is_empty());
                let id: u32 = words.nth(1).unwrap().parse().unwrap();
                let version: u32 = words.next().unwrap().parse().unwrap();
                let line = lines.iter().find(|line| line.id == id);
                let line = line.unwrap_or_else(|| panic!("{step}: {name} is gone"));
                assert_eq!(line.version, version, "{step}: {name} is old");
                let last = row.node.kids.len() - 1;
                let kids = row.node.places(&mut ui.shop, row.at.size());
                let ends = px(kids[last].bottom()) - px(row.at.height);
                assert!(ends.abs() <= 1, "{step}: {name} is {ends} off its height");
            }
            for pair in rows.windows(2) {
                let (above, below) = (pair[0].at, pair[1].at);
                assert_eq!(px(above.bottom()), px(below.y), "{step}: a gap");
            }
            let ids = |at: usize| rows.get(at).map(|it| it.node.name());
            let (first, last) = (rows.first().expect("a row"), rows.last().expect("a row"));
            let is = |line: &Line, name: Option<String>| {
                name.is_some_and(|name| name.starts_with(&format!("row {} ", line.id)))
            };
            let starts = is(&lines[0], ids(0));
            let ends = is(lines.last().unwrap(), ids(rows.len() - 1));
            assert!(
                px(first.at.y) <= px(view.y) || starts,
                "{step}: empty at the top"
            );
            assert!(
                px(last.at.bottom()) >= px(view.bottom()) || ends,
                "{step}: empty at the foot"
            );
        });
    }

    /// The list's first or last row is against its edge, where there is
    /// nowhere further to go.
    fn at_an_end(&self) -> bool {
        self.ui(|ui| {
            let list = ui.lists.values().next().expect("the list").borrow();
            let [above, below] = list.beyond();
            above <= 0 || below <= 0
        })
    }
}

#[test]
fn nothing_moves_the_reader_but_the_reader() {
    scripts(0..15, 1.0);
}

#[test]
fn nothing_moves_the_reader_at_one_and_a_quarter() {
    scripts(15..30, 1.25);
}

#[test]
fn nothing_moves_the_reader_at_one_and_a_half() {
    scripts(30..45, 1.5);
}

#[test]
fn nothing_moves_the_reader_at_twice_the_size() {
    scripts(45..60, 2.0);
}

/// Long scripts of arrivals, folds, widths and scrolling. After every step
/// that is not the reader's the line they are on is where it was, and what is
/// on screen is measured, whole and new.
fn scripts(seeds: Range<u64>, scale: f32) {
    for seed in seeds {
        let mut dice = Dice(seed * 7919 + 1);
        let mut id = 40 + dice.roll(100);
        let lines = (0..id).map(|id| dice.line(id)).collect();
        let around = Around {
            scale,
            width: (400.0 * scale) as u32,
            height: (300.0 * scale) as u32,
            reduced_motion: dice.roll(2) == 0,
            scroll_bars: [ScrollBars::Overlay, ScrollBars::Always][dice.roll(2) as usize],
            ..AROUND
        };
        let mut screen = shown_in(around, lines, if seed % 3 == 0 { plain } else { chat });
        let mut held = 0;
        // What they read stays the same until they move, as rows are broken
        // into other lines around it.
        let mut eye = None;
        for step in 0..150 {
            let follows = screen.told().at_end && seed % 3 != 0;
            eye = eye.or_else(|| screen.eye());
            let count = screen.made(|made| made.lines.len()) as u32;
            let any = screen.made(|made| made.lines[dice.roll(count) as usize].id);
            let kind = dice.roll(16);
            let what = format!("seed {seed} step {step} kind {kind}");
            let mut theirs = false;
            match kind {
                0 | 1 => {
                    let more = 1 + dice.roll(4);
                    screen.push((id..id + more).map(|id| dice.line(id)).collect());
                    id += more;
                }
                2 => {
                    let page = 5 + dice.roll(30);
                    screen.put_first((id..id + page).map(|id| dice.line(id)).collect());
                    id += page;
                }
                3 | 4 => {
                    let (at, block) = (dice.roll(4) as usize, dice.block());
                    let eye = eye.clone();
                    screen.change(move |made| {
                        made.change(any, |line| {
                            let at = at % line.blocks.len();
                            // The line being read is not itself rewritten.
                            let name = format!("{}/{}", line.id, line.blocks[at].0);
                            if eye.is_none_or(|eye| eye.name != name) {
                                line.blocks[at].1 = block;
                            }
                        });
                    });
                }
                5 => {
                    let eye = eye.clone();
                    screen.change(move |made| {
                        let read = eye.map(|eye| eye.name);
                        let here = read.and_then(|it| it.split('/').next()?.parse().ok());
                        if here != Some(any) && made.lines.len() > 20 {
                            made.lines().retain(|line| line.id != any);
                        }
                    });
                }
                6 => {
                    let wide = (150 + dice.roll(400)) as f32;
                    screen.around(|around| around.width = (wide * around.scale) as u32);
                }
                7 => {
                    let under = dice.roll(120) as f32;
                    screen.change(move |made| made.under = under);
                }
                8 => screen.change(move |made| {
                    let line = made.lines.iter().find(|line| line.id == any);
                    if line.is_some_and(|line| line.folded.is_some()) {
                        made.step(Do::Fold(any));
                    }
                }),
                9 => {
                    theirs = true;
                    screen.go(to(
                        any,
                        Spot::Line(dice.roll(100) as f32),
                        dice.roll(2) == 0,
                    ));
                }
                10 => {
                    theirs = true;
                    let keys = [Key::PageUp, Key::PageDown, Key::PageUp, Key::Home, Key::End];
                    screen.key_with(keys[dice.roll(5) as usize], Modifiers::default());
                }
                _ => {
                    theirs = true;
                    let by = dice.roll(1500) as f32 - 700.0;
                    let how = [Scrolling::Wheel, Scrolling::Momentum][dice.roll(2) as usize];
                    screen.scroll(by, how);
                }
            }
            if theirs || follows {
                eye = None;
            }
            if theirs {
                screen.pass(2000);
            } else if let Some(read) = eye.clone() {
                let now = match read.word {
                    Some(word) if screen.try_top(&read.name).is_some() => {
                        Some(letter(&screen, &read.name, word))
                    }
                    _ => screen.try_top(&read.name),
                };
                if now != Some(read.y) {
                    assert!(screen.at_an_end(), "{what}: {read:?} is at {now:?}");
                    eye = None;
                } else {
                    held += 1;
                }
            } else if follows {
                let [above, below] = screen.ui(|ui| {
                    ui.lists
                        .values()
                        .next()
                        .expect("the list")
                        .borrow()
                        .beyond()
                });
                assert!(
                    below == 0 || (above <= 0 && below < 0),
                    "{what}: {below} from the end"
                );
            }
            screen.is_whole(&what);
        }
        assert!(held > 5 || seed % 3 != 0, "seed {seed} held {held}");
    }
}

// What a list moves under the pointer.

#[test]
fn a_second_press_is_not_for_the_row_that_came_under_the_pointer() {
    let folds = |id| Line {
        blocks: Vec::new(),
        folded: Some((false, 10.0)),
        ..line(id, 0.0)
    };
    let mut screen = shown((0..5).map(folds).collect(), plain);
    let open = |screen: &Screen| {
        let is = |line: &&Rc<Line>| line.folded.is_some_and(|(open, _)| open);
        screen.made(|made| {
            made.lines
                .iter()
                .filter(is)
                .map(|line| line.id)
                .collect::<Vec<_>>()
        })
    };
    let goes = |screen: &Screen, id| {
        screen.change(move |made| made.lines().retain(|line| line.id != id));
        screen.turns.frame(screen.now);
    };
    let press = |screen: &Screen| {
        screen.pointer(5.0, 50.0, Input::Down);
        screen.pointer(5.0, 50.0, Input::Up);
    };
    press(&screen);
    assert_eq!(open(&screen), [0]);
    goes(&screen, 0);
    press(&screen);
    assert_eq!(open(&screen), [], "it was meant for the row before");
    screen.pass(600);
    press(&screen);
    assert_eq!(open(&screen), [1], "they have seen what is there now");
    goes(&screen, 1);
    screen.press("fold 3");
    assert_eq!(open(&screen), [3], "another is pressed at once");
    press(&screen);
    let was = open(&screen);
    screen.pointer(60.0, 50.0, |press| Input::Moved(press.at));
    screen.pointer(5.0, 50.0, |press| Input::Moved(press.at));
    press(&screen);
    assert_ne!(open(&screen), was, "they came back to it");
}
