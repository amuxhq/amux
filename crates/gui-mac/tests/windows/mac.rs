use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gui::geom::{Point, Round, point, rect, size};
use gui::paint::{Breath, Paint, Rgba, Shape, What};
use gui::turns::Turns;
use gui::web::{Answer, NewPage, Proxy, Said, Visit};
use gui::window::{
    Ask, Button, Clip, Content, Input, Key, KeyPress, Life, Modifiers, Opening, Scrolling, Under,
    Window as _,
};
use gui_mac::{Window, page, unseen};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSWindowButton,
};
use objc2_core_graphics::{CGEvent, CGEventField, CGScrollEventUnit};
use objc2_foundation::{
    NSArray, NSNotFound, NSPoint, NSRange, NSRect, NSSize, NSString, ns_string,
};

use crate::sample::{ACCENT, BUTTON, CARD, GROUND, PANEL, Sample, TITLE_ROW, near};
use crate::writing::{self, Writing, written};

struct Quiet;

impl Life for Quiet {
    fn name(&self) -> &str {
        "Sample"
    }
    fn started(&self) {}
    fn reopened(&self) {}
    fn closed(&self, _: &str) {}
    fn quitting(&self) {}
    fn woken(&self) {}
}

pub fn main() {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    unseen::start(Rc::new(Quiet));
    let mut failed = Vec::new();
    for (name, case) in CASES {
        if !wanted.is_empty() && !wanted.iter().any(|it| name.contains(it.as_str())) {
            continue;
        }
        let from = Instant::now();
        let passed = catch_unwind(AssertUnwindSafe(case)).is_ok();
        println!(
            "{} {name} {:?}",
            if passed { "ok  " } else { "FAIL" },
            from.elapsed()
        );
        if !passed {
            failed.push(*name);
        }
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}

const CASES: &[(&str, fn())] = &[
    ("it draws what it is given, in light and in dark", draws),
    ("it draws only when something changed", rests),
    ("what breathes does so with nothing drawn", breathes),
    (
        "its contents change size in the same step as the window",
        resizes,
    ),
    (
        "the title row holds the system's buttons and moves the window",
        title_row,
    ),
    ("a key goes to the menus or the content", keys),
    ("a person writes in a field", writes),
    ("an input method composes in a field", composes),
    (
        "the pointer, a second button and scrolling are told as they are",
        pointer,
    ),
    ("the clipboard carries words, files and pictures", clipboard),
    ("VoiceOver reads what is drawn and presses it", voice_over),
    (
        "VoiceOver reads what is written and writes in it",
        written_aloud,
    ),
    ("a page shows in its place, under what covers it", page),
    (
        "a page goes through its device's proxy and never to this Mac",
        proxied,
    ),
    (
        "a page of another device never reaches this Mac's own address",
        own_address,
    ),
    ("a page closed while it is made goes nowhere", closed_early),
    ("back from a page that did not load is the one before", back),
    (
        "a page that may reach this Mac and one that may not share nothing",
        remembered,
    ),
    ("a dialog says which site asks, and only in sight", dialogs),
    ("two windows are drawn and told apart", two_windows),
];

const ONCE: Duration = Duration::from_millis(60);

fn open() -> (Window, Rc<Sample>) {
    let sample = Sample::new();
    let how = Opening {
        name: "sample",
        size: size(800.0, 500.0),
        title_row: Some(TITLE_ROW),
    };
    let window = Window::unseen(how, sample.clone());
    unseen::turn(ONCE);
    (window, sample)
}

/// Runs the app until something is so.
fn until(what: &str, so: impl Fn() -> bool) {
    let from = Instant::now();
    while !so() {
        assert!(from.elapsed() < Duration::from_secs(10), "not yet: {what}");
        unseen::turn(Duration::from_millis(5));
    }
}

/// Waits for the window server to show a colour at a place in points.
fn shows(window: &Window, at: Point, color: Rgba) {
    until(&format!("{color:?} at {at:?}"), || {
        window.photograph().is_some_and(|it| near(it.at(at), color))
    });
}

/// Keeps a picture to look at, where the run says to.
fn keep(window: &Window, name: &str) {
    if let Ok(folder) = std::env::var("PICTURES") {
        let picture = window.photograph().expect("a picture of the window");
        std::fs::write(format!("{folder}/{name}.png"), picture.png()).expect("room for it");
    }
}

fn look(window: &Window, dark: bool) {
    let name = unsafe {
        match dark {
            true => NSAppearanceNameDarkAqua,
            false => NSAppearanceNameAqua,
        }
    };
    let look = NSAppearance::appearanceNamed(name);
    window.ns_window().setAppearance(look.as_deref());
}

// Events, as the window server would hand them over.

/// From the content's points, down from its top, to the window's.
fn place(window: &Window, at: Point) -> NSPoint {
    let height = window.content_view().bounds().size.height;
    NSPoint::new(at.x.into(), height - f64::from(at.y))
}

fn mouse(window: &Window, what: NSEventType, at: Point, flags: NSEventModifierFlags) {
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        what,
        place(window, at),
        flags,
        0.0,
        window.ns_window().windowNumber(),
        None,
        0,
        1,
        1.0,
    )
    .expect("an event");
    window.send(&event);
}

fn click(window: &Window, at: Point) {
    let none = NSEventModifierFlags::empty();
    mouse(window, NSEventType::LeftMouseDown, at, none);
    mouse(window, NSEventType::LeftMouseUp, at, none);
}

fn key(window: &Window, typed: &str, code: u16, flags: NSEventModifierFlags) -> Retained<NSEvent> {
    let typed = NSString::from_str(typed);
    NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown,
        NSPoint::ZERO,
        flags,
        0.0,
        window.ns_window().windowNumber(),
        None,
        &typed,
        &typed,
        false,
        code,
    )
    .expect("an event")
}

fn draws() {
    let (window, sample) = open();
    for dark in [true, false] {
        look(&window, dark);
        until("told of it", || sample.around_now().dark == dark);
        shows(&window, point(300.0, 10.0), GROUND.now(dark));
        shows(&window, point(50.0, 250.0), PANEL.now(dark));
        shows(&window, point(30.0, 88.0), ACCENT.now(dark));
        keep(&window, if dark { "dark" } else { "light" });
        // The words on the button are there too, in white.
        let picture = window.photograph().expect("a picture");
        let half = |it: std::ops::Range<u16>| it.map(|it| f32::from(it) / 2.0);
        let places = half(60..240).flat_map(|x| half(150..200).map(move |y| point(x, y)));
        let white = places
            .filter(|at| near(picture.at(*at), Rgba::WHITE))
            .count();
        assert!((60..1500).contains(&white), "{white} white pixels");
    }
}

fn rests() {
    let (window, sample) = open();
    unseen::turn(Duration::from_millis(200));
    let before = sample.drawn.get();
    unseen::turn(Duration::from_millis(300));
    assert_eq!(sample.drawn.get(), before, "nothing moved");
    // Something moving is drawn again and again.
    sample.breathing.set(true);
    gui_mac::wake();
    until("it moves", || sample.drawn.get() >= before + 5);
    sample.breathing.set(false);
    unseen::turn(ONCE);
    let before = sample.drawn.get();
    unseen::turn(Duration::from_millis(200));
    assert_eq!(sample.drawn.get(), before, "at rest again");
    // It has let go of all it drew in but what is on screen, which stays.
    look(&window, true);
    shows(&window, point(50.0, 250.0), PANEL.now(true));
    unseen::turn(Duration::from_millis(1300));
    shows(&window, point(50.0, 250.0), PANEL.now(true));
    look(&window, false);
    shows(&window, point(50.0, 250.0), PANEL.now(false));
}

fn breathes() {
    let (window, sample) = open();
    let at = rect(100.0, 500.0, 40.0, 40.0);
    let clip = Round::from(rect(0.0, 0.0, at.width, at.height));
    let shape = Shape {
        at: clip,
        fill: [ACCENT.now(false); 2],
        border: 0.0,
        border_color: Rgba::CLEAR,
        soft: 0.0,
    };
    sample.breath.replace(Some(Breath {
        layer: 0,
        over: Duration::from_millis(850),
        at,
        paint: Paint {
            clip,
            what: What::Shape(shape),
        },
    }));
    sample.moved();
    gui_mac::wake();
    unseen::turn(ONCE);
    let middle = at.centre() * (1.0 / sample.around_now().scale);
    let breathes = || {
        let seen: Vec<_> = (0..8)
            .map(|_| {
                unseen::turn(Duration::from_millis(110));
                window.photograph().and_then(|it| it.at(middle))
            })
            .collect();
        let seen = seen.iter().flatten().map(|[red, ..]| *red);
        let (least, most) = (seen.clone().min(), seen.max());
        most.zip(least)
            .is_some_and(|(most, least)| most - least > 5)
    };
    let drawn = sample.drawn.get();
    assert!(breathes());
    assert_eq!(sample.drawn.get(), drawn, "nothing is drawn for it");
    window.ns_window().orderOut(None);
    unseen::turn(ONCE);
    window.ns_window().orderBack(None);
    assert!(breathes(), "it goes on where the window was put away");
    sample.breath.replace(None);
    sample.moved();
    gui_mac::wake();
    unseen::turn(ONCE);
    shows(&window, middle, PANEL.now(sample.around_now().dark));
}

fn resizes() {
    let (window, sample) = open();
    for (width, height) in [(900.0, 600.0), (640.0, 420.0), (1100.0, 500.0)] {
        window.resize(width, height);
        // Laid out as the system does before it shows the new size, with no
        // refresh in between.
        window.ns_window().displayIfNeeded();
        let around = sample.around_now();
        let drawn = sample.last().expect("drawn");
        assert_eq!((around.width, around.height), (drawn.width, drawn.height));
        assert_eq!(f64::from(around.width), width * f64::from(around.scale));
        let edge = point(width as f32 / 2.0, height as f32 - 3.0);
        shows(&window, edge, GROUND.now(around.dark));
    }
    // It goes no smaller than its content works at.
    let least = window.ns_window().contentMinSize();
    assert_eq!((least.width, least.height), (400.0, 300.0));
}

fn title_row() {
    let (window, sample) = open();
    for size in [(800.0, 500.0), (1000.0, 640.0)] {
        window.resize(size.0, size.1);
        unseen::turn(ONCE);
        let close = window
            .ns_window()
            .standardWindowButton(NSWindowButton::CloseButton);
        let close = close.expect("a close button");
        let at = close.convertRect_toView(close.bounds(), None);
        let middle = window.ns_window().frame().size.height - at.origin.y - at.size.height / 2.0;
        assert!(
            (middle - f64::from(TITLE_ROW) / 2.0).abs() <= 1.0,
            "{middle} down"
        );
        assert!((at.origin.x - 17.0).abs() <= 1.0, "{} in", at.origin.x);
    }
    // As the system does by itself when it goes dark, with no event after.
    let close = window.ns_window();
    let close = close.standardWindowButton(NSWindowButton::CloseButton);
    let bar = close.and_then(|it| unsafe { it.superview() });
    let holder = bar.and_then(|it| unsafe { it.superview() }).expect("a bar");
    let kept = holder.frame();
    let (low, short) = (NSPoint::new(0.0, 608.0), NSSize::new(1000.0, 32.0));
    holder.setFrame(NSRect::new(low, short));
    assert_eq!(holder.frame(), kept);
    assert_eq!(sample.around_now().buttons, [160.0, 0.0]);
    // Its ground is the window's: the content hears of no press there. Only
    // the first press, since a move would bring the window onto a display.
    assert_eq!(sample.under(point(900.0, 40.0)), Under::Title);
    assert!(!window.ns_window().isMovable());
}

fn keys() {
    let (window, sample) = open();
    let none = NSEventModifierFlags::empty();
    window.send(&key(&window, "a", 0, none));
    let told = sample.told.take();
    assert!(
        told.contains(&Input::Key(KeyPress {
            key: Key::Char('a'),
            modifiers: Modifiers::default(),
            repeat: false,
        })),
        "{told:?}"
    );

    // Command with a full stop, which the toolkit reads as Escape: the system
    // offers Command keys round as shortcuts before anything else.
    let stop = key(&window, ".", 47, NSEventModifierFlags::Command);
    assert!(window.ns_window().performKeyEquivalent(&stop));
    unseen::turn(ONCE);
    let told = sample.told.take();
    assert!(
        told.contains(&Input::Key(KeyPress {
            key: Key::Char('.'),
            modifiers: Modifiers {
                command: true,
                ..Modifiers::default()
            },
            repeat: false,
        })),
        "{told:?}"
    );

    // The menu bar's shortcuts, and its system items beside them.
    let mtm = MainThreadMarker::new().expect("the first thread");
    let bar = NSApplication::sharedApplication(mtm)
        .mainMenu()
        .expect("a menu bar");
    let names: Vec<_> = bar
        .itemArray()
        .iter()
        .map(|it| it.title().to_string())
        .collect();
    assert_eq!(names, ["Sample", "Edit", "Window", "Help"]);
    let own = bar
        .itemAtIndex(0)
        .and_then(|it| it.submenu())
        .expect("the app's own");
    assert!(own.indexOfItemWithTitle(ns_string!("Quit Sample")) > 0);
    assert!(own.indexOfItemWithTitle(ns_string!("Press")) > 0);
    let before = sample.presses.get();
    assert!(bar.performKeyEquivalent(&key(&window, "p", 35, NSEventModifierFlags::Command)));
    assert_eq!(sample.presses.get(), before + 1);
}

/// A window with a field in it that has the keyboard.
fn open_field() -> (Window, Rc<Turns<Writing>>) {
    let turns = Writing::new();
    let how = Opening {
        name: "writing",
        size: size(480.0, 200.0),
        title_row: None,
    };
    let window = Window::unseen(how, turns.clone());
    unseen::turn(ONCE);
    click(&window, point(writing::IN + 4.0, writing::IN + 8.0));
    (window, turns)
}

fn writes() {
    let (window, turns) = open_field();
    let held: Rc<dyn gui::window::Window> = Rc::new(window.clone());
    turns.in_window(&held);
    let none = NSEventModifierFlags::empty();
    let says = |words: &str| {
        assert_eq!(written(&turns), words);
        turns.look(|app, _| assert_eq!(app.text.words, words));
    };
    for (typed, code) in [("h", 4), ("i", 34), ("t", 17)] {
        window.send(&key(&window, typed, code, none));
    }
    says("hit");
    // What types nothing is the field's to do, by its own list of keys.
    window.send(&key(&window, "\u{7f}", 51, none));
    says("hi");
    window.send(&key(&window, "\u{f702}", 123, none));
    window.send(&key(&window, "o", 31, none));
    says("hoi");
    window.send(&key(&window, "\r", 36, none));
    says("ho\ni");
    window.send(&key(&window, "\u{1}", 0, NSEventModifierFlags::Control));
    window.send(&key(&window, "a", 0, none));
    says("ho\nai");

    // To the window itself: the system would look for the one in front.
    let mtm = MainThreadMarker::new().expect("the first thread");
    let choose = |name: &str| {
        let app = NSApplication::sharedApplication(mtm);
        let edit = app
            .mainMenu()
            .and_then(|bar| bar.itemWithTitle(ns_string!("Edit")));
        let edit = edit.and_then(|it| it.submenu()).expect("an Edit menu");
        let item = edit
            .itemWithTitle(&NSString::from_str(name))
            .expect("the item");
        let action = item.action().expect("something it does");
        unsafe { app.sendAction_to_from(action, Some(&window.content_view()), Some(&item)) }
    };
    choose("Select All");
    choose("Cut");
    says("");
    choose("Paste");
    choose("Paste");
    says("ho\naiho\nai");
    choose("Undo");
    says("ho\nai");
}

fn composes() {
    let (window, turns) = open_field();
    let view = window.content_view();
    let words = |words: &str| NSString::from_str(words);
    let nowhere = NSRange::new(NSNotFound as usize, 0);
    let mark = |with: &str, at: usize| {
        let with = words(with);
        let selected = NSRange::new(at, 0);
        let _: () = unsafe {
            msg_send![&*view, setMarkedText: &*with, selectedRange: selected, replacementRange: nowhere]
        };
    };
    let marked = || -> NSRange { unsafe { msg_send![&*view, markedRange] } };
    let put = |with: &str, over: NSRange| {
        let with = words(with);
        let _: () = unsafe { msg_send![&*view, insertText: &*with, replacementRange: over] };
    };
    put("ab", nowhere);
    mark("に", 1);
    mark("にほ", 2);
    assert_eq!(written(&turns), "abにほ");
    assert_eq!(marked(), NSRange::new(2, 2));
    let empty = window.photograph().expect("a picture").png();
    until("what is composed shows", || {
        window.photograph().is_some_and(|it| it.png() != empty)
    });
    keep(&window, "composing");
    // Where its candidates go: under what is being composed, on screen.
    let mut actual = nowhere;
    let at: NSRect = unsafe {
        msg_send![&*view, firstRectForCharacterRange: marked(), actualRange: &mut actual]
    };
    let there =
        writing::place(&turns, 2..4) * (1.0 / window.ns_window().backingScaleFactor() as f32);
    let corner = NSRect::new(place(&window, there.at()), NSSize::ZERO);
    let corner = window.ns_window().convertRectToScreen(corner);
    assert_eq!(actual, NSRange::new(2, 2));
    assert!(there.x > writing::IN && at.size.width > 0.0);
    assert!((at.origin.x - corner.origin.x).abs() < 0.1);
    assert!((at.origin.y + at.size.height - corner.origin.y).abs() < 0.1);
    put("日本", nowhere);
    assert_eq!(written(&turns), "ab日本");
    assert_eq!(marked().length, 0);
    // Taken back to nothing.
    mark("x", 1);
    mark("", 0);
    assert_eq!(written(&turns), "ab日本");
    // An accent picked from under a held key takes the letter's place.
    put("e", nowhere);
    put("é", NSRange::new(4, 1));
    assert_eq!(written(&turns), "ab日本é");
    // A press ends it, and what was composed stays.
    mark("ん", 1);
    click(&window, point(writing::IN + 1.0, writing::IN + 8.0));
    assert_eq!(marked().length, 0);
    turns.look(|app, _| assert_eq!(app.text.words, "ab日本éん"));
}

fn pointer() {
    let (window, sample) = open();
    let none = NSEventModifierFlags::empty();
    click(&window, BUTTON.centre());
    assert_eq!(sample.presses.get(), 1);
    sample.told.take();
    mouse(
        &window,
        NSEventType::LeftMouseDown,
        point(500.0, 300.0),
        NSEventModifierFlags::Control,
    );
    mouse(
        &window,
        NSEventType::LeftMouseDragged,
        point(510.0, 320.0),
        none,
    );
    mouse(&window, NSEventType::LeftMouseUp, point(510.0, 320.0), none);
    let told = sample.told.take();
    let [Input::Down(down), Input::Moved(moved), Input::Up(up)] = &told[..] else {
        panic!("{told:?}");
    };
    assert_eq!((down.button, up.button), (Button::Second, Button::Second));
    assert_eq!(
        (down.at, *moved),
        (point(1000.0, 600.0), point(1020.0, 640.0))
    );

    // Fingers, then the coast after them.
    let scroll = |by: i32, phase: i64, coast: i64| {
        let event = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 1, by, 0, 0);
        let event = event.expect("an event");
        CGEvent::set_integer_value_field(
            Some(&event),
            CGEventField::ScrollWheelEventScrollPhase,
            phase,
        );
        CGEvent::set_integer_value_field(
            Some(&event),
            CGEventField::ScrollWheelEventMomentumPhase,
            coast,
        );
        let event = NSEvent::eventWithCGEvent(&event).expect("an event");
        let _: () = unsafe { msg_send![&*window.content_view(), scrollWheel: &*event] };
        match sample.told.borrow().last() {
            Some(Input::Scroll(scroll)) => (scroll.how, scroll.by.y),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(scroll(-12, 1, 0), (Scrolling::Fingers, -24.0));
    assert_eq!(scroll(0, 4, 0), (Scrolling::Lifted, 0.0));
    assert_eq!(scroll(-7, 0, 2), (Scrolling::Momentum, -14.0));
}

fn clipboard() {
    let (window, sample) = open();
    let clip = Clip {
        text: Some("some words\n".into()),
        files: vec!["/tmp/a file.txt".into()],
        picture: Some(window.photograph().expect("a picture").png()),
        own: None,
    };
    window.ask(Ask::Copy(clip.clone()));
    window.ask(Ask::Paste);
    let told = sample.told.borrow().last().cloned();
    assert!(
        told == Some(Input::Pasted(clip)),
        "what was copied came back changed"
    );
}

fn voice_over() {
    let (window, sample) = open();
    let view = window.content_view();
    let children = || -> Retained<NSArray> { unsafe { msg_send![&*view, accessibilityChildren] } };
    let root = children().firstObject().expect("something to read");
    let inside: Retained<NSArray> = unsafe { msg_send![&*root, accessibilityChildren] };
    let label = |of: &AnyObject| -> String {
        let said: Option<Retained<NSString>> = unsafe { msg_send![of, accessibilityTitle] };
        said.map(|it| it.to_string()).unwrap_or_default()
    };
    let button = inside.firstObject().expect("the button");
    assert_eq!(label(&button), "Pressed 0");
    let at: NSRect = unsafe { msg_send![&*button, accessibilityFrame] };
    assert_eq!((at.size.width, at.size.height), (120.0, 32.0));
    let pressed: bool = unsafe { msg_send![&*button, accessibilityPerformPress] };
    assert!(pressed);
    assert_eq!(sample.presses.get(), 1);
    // Read again once drawn, by the same element.
    until("the new words", || label(&button) == "Pressed 1");
    let middle = NSPoint::new(at.origin.x + 5.0, at.origin.y + 5.0);
    let found: Option<Retained<AnyObject>> =
        unsafe { msg_send![&*view, accessibilityHitTest: middle] };
    assert_eq!(found.map(|it| label(&it)).as_deref(), Some("Pressed 1"));
}

fn written_aloud() {
    let (window, turns) = open_field();
    let put = NSString::from_str("some words\nand 日本 more");
    let nowhere = NSRange::new(NSNotFound as usize, 0);
    let view = window.content_view();
    let _: () = unsafe { msg_send![&*view, insertText: &*put, replacementRange: nowhere] };
    let field: Option<Retained<AnyObject>> =
        unsafe { msg_send![&*view, accessibilityFocusedUIElement] };
    let field = field.expect("the field, which has the keyboard");
    let value = || -> String {
        let said: Option<Retained<NSString>> = unsafe { msg_send![&*field, accessibilityValue] };
        said.map(|it| it.to_string()).unwrap_or_default()
    };
    let selected = || -> NSRange { unsafe { msg_send![&*field, accessibilitySelectedTextRange] } };
    until("what was written is read", || value() == written(&turns));
    assert_eq!(value(), "some words\nand 日本 more");
    assert_eq!(selected(), NSRange::new(22, 0));
    // Counted as AppKit counts, and by lines.
    let part: Retained<NSString> =
        unsafe { msg_send![&*field, accessibilityStringForRange: NSRange::new(15, 2)] };
    assert_eq!(part.to_string(), "日本");
    let line: isize = unsafe { msg_send![&*field, accessibilityInsertionPointLineNumber] };
    assert_eq!(line, 1);

    let word = NSRange::new(5, 5);
    let _: () = unsafe { msg_send![&*field, setAccessibilitySelectedTextRange: word] };
    until("the words are selected", || selected() == word);
    let selection = turns.typing().expect("the field").selection();
    assert_eq!((selection.from, selection.to), (5, 10));
    let other = NSString::from_str("other things");
    let _: () = unsafe { msg_send![&*field, setAccessibilityValue: &*other] };
    until("they are others", || value() == "other things");
    turns.look(|app, _| assert_eq!(app.text.words, "other things"));
}

fn new_page(said: &Rc<RefCell<Vec<Said>>>, this_device: bool, proxy: Option<Proxy>) -> NewPage {
    let said = said.clone();
    NewPage {
        remembered: None,
        proxy,
        this_device,
        answered: Some("sample-page"),
        may_go: Rc::new(|address| !address.contains("elsewhere")),
        said: Rc::new(move |it| said.borrow_mut().push(it)),
    }
}

fn page() {
    let (window, sample) = open();
    let said: Rc<RefCell<Vec<Said>>> = Rc::default();
    page::open(1, new_page(&said, true, None));
    page::go(1, Visit::To("sample-page://file/a.html".into()));
    sample.page.set(Some(1));
    sample.moved();
    gui_mac::wake();
    let asked = || {
        said.borrow().iter().find_map(|it| match it {
            Said::Asks { request, address } => Some((*request, address.clone())),
            _ => None,
        })
    };
    until("the page asks for its file", || asked().is_some());
    let (request, address) = asked().expect("asked");
    assert_eq!(address, "sample-page://file/a.html");
    let words = "<body style='background:#00c000;margin:0'><input>\
        <script>document.addEventListener('mousedown', () => location.hash = 'pressed');
        const seen = () => document.visibilityState == 'visible' && (location.hash = 'seen');
        document.addEventListener('visibilitychange', seen); seen()</script>";
    page::answer(
        request,
        Answer::Found {
            mime: "text/html".into(),
            bytes: words.into(),
        },
    );
    until("it loads", || said.borrow().contains(&Said::Loaded));
    // It tells what happens to it by changing its address.
    let tells = |what: &str| {
        said.borrow()
            .iter()
            .any(|it| matches!(it, Said::Stands(it) if it.address.ends_with(what)))
    };
    // WebKit promises to paint only a page it takes for seen.
    until("it knows it is seen", || tells("#seen"));
    let green = Rgba::hex(0x00C000);
    shows(&window, point(40.0, 400.0), green);
    // What covers it hides it, and has the presses there.
    shows(
        &window,
        point(CARD.x + 100.0, CARD.y + 60.0),
        PANEL.now(sample.around_now().dark),
    );
    keep(&window, "page");
    sample.told.take();
    click(&window, point(CARD.x + 20.0, CARD.y + 60.0));
    assert!(matches!(sample.told.borrow()[0], Input::Down(_)));
    unseen::turn(Duration::from_millis(100));
    let pressed = || tells("#pressed");
    assert!(!pressed(), "the page heard a press on what covers it");
    sample.told.take();
    window.press_page(60.0, 380.0);
    until("the page hears of it", pressed);
    let told = sample.told.take();
    assert!(told.contains(&Input::PageHasKeys(1)), "{told:?}");
    assert!(
        !told.iter().any(|it| matches!(it, Input::Down(_))),
        "{told:?}"
    );
    // Tab goes to its one field, and then past it.
    let tab = key(&window, "\t", 48, NSEventModifierFlags::empty());
    let web = window
        .ns_window()
        .firstResponder()
        .expect("the page has it");
    web.keyDown(&tab);
    unseen::turn(Duration::from_millis(100));
    web.keyDown(&tab);
    let left = Input::LeftPage {
        page: 1,
        back: false,
    };
    until("it is left", || sample.told.borrow().contains(&left));
    // A press on the content takes the keyboard back.
    click(&window, point(100.0, 140.0));
    unseen::turn(ONCE);
    let holder = window
        .ns_window()
        .firstResponder()
        .expect("something has it");
    assert!(std::ptr::addr_eq(&*holder, &*window.content_view()));
    // Away from its place it is kept.
    sample.page.set(None);
    sample.moved();
    gui_mac::wake();
    shows(
        &window,
        point(40.0, 400.0),
        PANEL.now(sample.around_now().dark),
    );
    page::close(1);
}

/// What a proxy was asked for: SOCKS, answering every name with one page.
fn socks(names: mpsc::Sender<String>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("bound").port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let names = names.clone();
            std::thread::spawn(move || serve(stream, &names));
        }
    });
    port
}

fn serve(mut stream: TcpStream, names: &mpsc::Sender<String>) -> Option<()> {
    let mut read = |some: usize| {
        let mut bytes = vec![0; some];
        stream.read_exact(&mut bytes).ok().map(|()| bytes)
    };
    let ways = read(2)?[1];
    read(ways.into())?;
    let mut answer = stream.try_clone().ok()?;
    answer.write_all(&[5, 0]).ok()?;
    let mut read = |some: usize| {
        let mut bytes = vec![0; some];
        stream.read_exact(&mut bytes).ok().map(|()| bytes)
    };
    let kind = read(4)?[3];
    let name = match kind {
        3 => {
            let long = read(1)?[0];
            String::from_utf8(read(long.into())?).ok()?
        }
        1 => format!("{:?}", read(4)?),
        _ => format!("{:?}", read(16)?),
    };
    read(2)?;
    let asks = name.starts_with("asks");
    let _ = names.send(name);
    answer.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 80]).ok()?;
    let mut request = [0; 4096];
    let _ = stream.read(&mut request).ok()?;
    let body = match asks {
        true => {
            "<iframe srcdoc=\"<script>alert('inside')</script>\"></iframe>\
            <script>alert('Your password?'); alert(window.RTCPeerConnection)</script>"
        }
        false => "<body>through</body>",
    };
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close";
    write!(
        answer,
        "{head}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .ok()
}

/// Whether anything was asked of a server. WebKit opens a connection before
/// its rules are looked at, and says nothing over it.
fn asked(server: &TcpListener) -> bool {
    let mut came = std::iter::from_fn(|| server.accept().ok());
    came.any(|(mut stream, _)| {
        let wait = Some(Duration::from_millis(300));
        stream.set_nonblocking(false).expect("a socket");
        stream.set_read_timeout(wait).expect("a socket");
        stream.read(&mut [0; 64]).is_ok_and(|read| read > 0)
    })
}

fn proxied() {
    let (window, sample) = open();
    let (names, heard) = mpsc::channel();
    let port = socks(names);
    // A server on this Mac, which another device's page must never reach.
    let here = TcpListener::bind("127.0.0.1:0").expect("a port");
    here.set_nonblocking(true)
        .expect("it may be asked and not wait");
    let here_port = here.local_addr().expect("bound").port();
    let said = Rc::default();
    let proxy = Proxy {
        port,
        names: vec!["app.test".into()],
    };
    page::open(2, new_page(&said, false, Some(proxy)));
    sample.page.set(Some(2));
    sample.moved();
    gui_mac::wake();
    for address in ["http://web.localhost:3000/", "http://app.test/"] {
        page::go(2, Visit::To(address.into()));
        until(address, || said.borrow().contains(&Said::Loaded));
        said.borrow_mut().clear();
        let name = heard.try_iter().next().expect("the proxy was asked");
        assert!(address.contains(&name), "{name}");
    }
    for name in [
        "localhost",
        "localhost.",
        "127.0.0.1",
        "some:body@127.0.0.1",
        "[::ffff:127.0.0.1]",
    ] {
        page::go(2, Visit::To(format!("http://{name}:{here_port}/")));
        until("it fails", || {
            said.borrow()
                .iter()
                .any(|it| matches!(it, Said::Failed { .. }))
        });
        said.borrow_mut().clear();
        assert!(!asked(&here), "{name} asked a server on this Mac");
    }
    // Its device gone, it fails rather than going anywhere else.
    page::proxy(
        2,
        Proxy {
            port: 1,
            names: vec![],
        },
    );
    page::go(2, Visit::To(format!("http://web.localhost:{here_port}/")));
    until("it fails", || {
        said.borrow()
            .iter()
            .any(|it| matches!(it, Said::Failed { .. }))
    });
    assert!(!asked(&here));
    page::close(2);
    drop(window);
}

/// This Mac's address on its network, without one there is nothing to reach.
fn own() -> Option<IpAddr> {
    // Sends nothing; the system only picks the address it would use.
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    Some(socket.local_addr().ok()?.ip())
}

fn own_address() {
    let Some(own) = own() else { return };
    let here = TcpListener::bind((own, 0)).expect("a port");
    here.set_nonblocking(true)
        .expect("it may be asked and not wait");
    let port = here.local_addr().expect("bound").port();
    let said = Rc::default();
    page::open(3, new_page(&said, false, None));
    let fails = |host: &str| {
        said.borrow_mut().clear();
        page::go(3, Visit::To(format!("http://{host}:{port}/")));
        until("it fails", || {
            let said = said.borrow();
            said.iter().any(|it| matches!(it, Said::Failed { .. }))
        });
        assert!(!asked(&here), "{host} asked a server on this Mac");
    };
    fails(&own.to_string());
    fails(&format!("some:body@{own}"));
    // A name that is not known for this Mac's until it is looked up.
    let name = Command::new("scutil")
        .args(["--get", "LocalHostName"])
        .output();
    let name = name.expect("macOS has it").stdout;
    let name = String::from_utf8_lossy(&name).trim().to_lowercase() + ".local";
    fails(&name);
    let called = Said::CalledThisDevice { host: name };
    assert!(said.borrow().contains(&called), "{:?}", said.borrow());
    page::close(3);
}

fn closed_early() {
    let (names, heard) = mpsc::channel();
    let proxy = Proxy {
        port: socks(names),
        names: vec![],
    };
    let said = Rc::default();
    page::open(4, new_page(&said, false, Some(proxy.clone())));
    page::go(4, Visit::To("http://closed.localhost/".into()));
    page::close(4);
    // One made after it has what it was waiting for, too.
    page::open(5, new_page(&Rc::default(), false, Some(proxy)));
    page::go(5, Visit::To("http://open.localhost/".into()));
    let asked = RefCell::new(Vec::new());
    until("the open one asks", || {
        asked.borrow_mut().extend(heard.try_iter());
        asked.borrow().iter().any(|it| it == "open.localhost")
    });
    assert_eq!(*asked.borrow(), ["open.localhost"]);
    assert!(said.borrow().is_empty(), "{:?}", said.borrow());
    page::close(5);
}

fn back() {
    let said = Rc::default();
    let (names, _heard) = mpsc::channel();
    let proxy = Proxy {
        port: socks(names),
        names: vec![],
    };
    page::open(9, new_page(&said, false, Some(proxy)));
    let goes = |to: &str, then: fn(&Said) -> bool| {
        said.borrow_mut().clear();
        page::go(9, Visit::To(to.into()));
        until(to, || said.borrow().iter().any(then));
    };
    let stands = |address: &str, back: bool| {
        let said = said.borrow();
        let last = said.iter().rev().find_map(|it| match it {
            Said::Stands(it) => Some((it.address.clone(), it.back)),
            _ => None,
        });
        last == Some((address.to_owned(), back))
    };
    let failed = |it: &Said| matches!(it, Said::Failed { .. });
    // The first page has nothing before it.
    goes("http://127.0.0.1:9/", failed);
    assert!(!said.borrow().iter().any(|it| match it {
        Said::Stands(it) => it.back,
        _ => false,
    }));
    goes("http://one.localhost/", |it| *it == Said::Loaded);
    goes("http://127.0.0.1:9/", failed);
    until("there is a way back", || {
        stands("http://one.localhost/", true)
    });
    said.borrow_mut().clear();
    page::go(9, Visit::Back);
    assert!(said.borrow().contains(&Said::Loaded), "it is there still");
    assert!(stands("http://one.localhost/", false));
    // And with one before that, back from there goes on.
    goes("http://two.localhost/", |it| *it == Said::Loaded);
    goes("http://127.0.0.1:9/", failed);
    page::go(9, Visit::Back);
    said.borrow_mut().clear();
    page::go(9, Visit::Back);
    until("it is the first", || stands("http://one.localhost/", false));
    page::close(9);
}

fn dialogs() {
    let (window, sample) = open();
    let (names, _heard) = mpsc::channel();
    let proxy = Proxy {
        port: socks(names),
        names: vec![],
    };
    let said = Rc::default();
    page::open(6, new_page(&said, false, Some(proxy)));
    let load = || {
        said.borrow_mut().clear();
        page::go(6, Visit::To("http://asks.localhost:3000/".into()));
        until("it loads", || said.borrow().contains(&Said::Loaded));
    };
    load();
    assert!(unseen::asked().is_empty(), "nobody sees whose dialog it is");
    sample.page.set(Some(6));
    sample.moved();
    gui_mac::wake();
    until("it is in the window", || {
        window.content_view().subviews().len() > 1
    });
    load();
    let mut asked = unseen::asked();
    asked.sort();
    assert_eq!(
        asked,
        [
            "asks.localhost:3000 says: Your password?",
            "asks.localhost:3000 says: inside",
            // What goes past the proxy is not there for it.
            "asks.localhost:3000 says: undefined",
        ]
    );
    page::close(6);
}

fn remembered() {
    // Its own, so what a run leaves is never another's.
    let id = u128::from(std::process::id()).to_be_bytes();
    let (names, heard) = mpsc::channel();
    let proxy = Proxy {
        port: socks(names),
        names: vec![],
    };
    let said = [Rc::default(), Rc::default()];
    for (number, this_device) in [(7, true), (8, false)] {
        let how = NewPage {
            remembered: Some(id),
            ..new_page(&said[number as usize - 7], this_device, Some(proxy.clone()))
        };
        // As in the app, where each event has a pool of its own: what stays
        // in one is a page still in use.
        autoreleasepool(|_| page::open(number, how));
    }
    // The one that may reach this Mac goes by itself, whoever came after it.
    let here = TcpListener::bind("127.0.0.1:0").expect("a port");
    here.set_nonblocking(true)
        .expect("it may be asked and not wait");
    let port = here.local_addr().expect("bound").port();
    for number in [8, 7] {
        autoreleasepool(|_| page::go(number, Visit::To(format!("http://127.0.0.1:{port}/"))));
        until("it is asked or refused", || match number {
            7 => asked(&here),
            _ => said[1]
                .borrow()
                .iter()
                .any(|it| matches!(it, Said::Failed { .. })),
        });
    }
    autoreleasepool(|_| page::go(8, Visit::To("http://app.localhost/".into())));
    until("it is asked", || heard.try_recv().is_ok());
    let forgotten = || {
        let gone = Rc::new(RefCell::new(None));
        let done = gone.clone();
        page::forget(id, move |it| {
            done.replace(Some(it));
        });
        until("it is known", || gone.borrow().is_some());
        gone.take()
    };
    autoreleasepool(|_| page::close(7));
    assert_eq!(forgotten(), Some(false), "the other is still open");
    autoreleasepool(|_| page::close(8));
    until("nothing is left of it", || forgotten() == Some(true));
}

fn two_windows() {
    let (first, one) = open();
    let (second, two) = open();
    click(&second, BUTTON.centre());
    assert_eq!((one.presses.get(), two.presses.get()), (0, 1));
    let before = one.drawn.get();
    unseen::turn(ONCE);
    assert_eq!(one.drawn.get(), before, "the other has nothing new");
    shows(&first, point(50.0, 250.0), PANEL.now(one.around_now().dark));
    shows(
        &second,
        point(50.0, 250.0),
        PANEL.now(two.around_now().dark),
    );
}
