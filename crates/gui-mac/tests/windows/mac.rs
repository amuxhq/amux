use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gui::geom::size;
use gui_mac::{App, Opening, Window, unseen};

use crate::sample::{GROUND, PANEL, Sample, TITLE_ROW, near};

struct Quiet;

impl App for Quiet {
    fn name(&self) -> &str {
        "Sample"
    }
    fn started(&self) {}
    fn reopened(&self) {}
    fn closed(&self, _: &Window) {}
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
        println!("{} {name} {:?}", if passed { "ok  " } else { "FAIL" }, from.elapsed());
        if !passed {
            failed.push(*name);
        }
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}

const CASES: &[(&str, fn())] = &[("it draws what it is given", draws)];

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

/// Keeps a picture to look at, where the run says to.
fn keep(window: &Window, name: &str) {
    if let Ok(folder) = std::env::var("PICTURES") {
        let picture = window.photograph().expect("a picture of the window");
        std::fs::write(format!("{folder}/{name}.png"), picture.png()).expect("room for it");
    }
}

fn draws() {
    let (window, sample) = open();
    unseen::turn(Duration::from_millis(400));
    keep(&window, "sample");
    let around = sample.around_now();
    println!("{around:?} drawn {}", sample.drawn.get());
    let picture = window.photograph().expect("a picture of the window");
    println!("{:?}", picture.size());
    let dark = around.dark;
    let found = picture.at(&[(600, 20), (100, 500)]);
    assert!(near(found[0], GROUND.now(dark)), "{found:?}");
    assert!(near(found[1], PANEL.now(dark)), "{found:?}");
}
