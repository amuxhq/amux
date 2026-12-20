//! The review benchmark: a large review open at full size, drawn and walked
//! as a person would, each step timed. Run it in a release build
//! (`just bench-review`); a debug build's numbers say little.

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, MouseEventKind};

use crate::seen::Seen;
use crate::stories::big_review;

/// What one kind of step cost, over its runs.
pub struct Timing {
    pub step: &'static str,
    pub runs: usize,
    pub median: Duration,
    pub p95: Duration,
    pub max: Duration,
}

pub struct Report {
    pub rows: usize,
    pub open: Duration,
    pub timings: Vec<Timing>,
}

fn timed(step: &'static str, runs: usize, mut each: impl FnMut()) -> Timing {
    let mut all: Vec<Duration> = (0..runs)
        .map(|_| {
            let began = Instant::now();
            each();
            began.elapsed()
        })
        .collect();
    all.sort();
    let at = |q: f64| all[((all.len() as f64 * q) as usize).min(all.len() - 1)];
    Timing {
        step,
        runs,
        median: at(0.5),
        p95: at(0.95),
        max: *all.last().expect("at least one run"),
    }
}

fn rows(seen: &Seen) -> usize {
    let chat = seen.chat().expect("the chat is open");
    seen.app
        .screen()
        .chats
        .get(&chat)
        .map_or(0, |pane| pane.review.iter().count())
}

/// Opens a review of `files` files of `lines` lines each in a terminal
/// `size` big, then times drawing, walking, jumping, scrolling and the
/// mouse passing over it.
pub fn review(files: usize, lines: usize, size: (u16, u16)) -> Report {
    let mut seen = big_review(files, lines, size);
    seen.app.never_check();
    let began = Instant::now();
    seen.chord('r');
    seen.w.settle();
    seen.press('f');
    seen.draw();
    let open = began.elapsed();
    let rows = rows(&seen);
    let (width, height) = size;
    let timings = vec![
        timed("draw, nothing changed", 100, || {
            seen.draw();
        }),
        timed("j (next line)", 200, || seen.press('j')),
        timed("J (next change)", 50, || seen.press('J')),
        timed("] (next file)", 20, || seen.press(']')),
        timed("wheel down", 100, || {
            seen.mouse(MouseEventKind::ScrollDown, width / 2, height / 2)
        }),
        timed("mouse moved", 200, || {
            seen.mouse(MouseEventKind::Moved, width / 3, height / 2)
        }),
        timed("page down", 20, || seen.code(KeyCode::PageDown)),
    ];
    Report {
        rows,
        open,
        timings,
    }
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ms = |d: Duration| d.as_secs_f64() * 1_000.0;
        writeln!(f, "review rows: {}", self.rows)?;
        writeln!(f, "open to first full frame: {:.1} ms", ms(self.open))?;
        writeln!(
            f,
            "{:<24} {:>5} {:>10} {:>10} {:>10}",
            "step", "runs", "median ms", "p95 ms", "max ms"
        )?;
        for t in &self.timings {
            writeln!(
                f,
                "{:<24} {:>5} {:>10.2} {:>10.2} {:>10.2}",
                t.step,
                t.runs,
                ms(t.median),
                ms(t.p95),
                ms(t.max)
            )?;
        }
        Ok(())
    }
}
