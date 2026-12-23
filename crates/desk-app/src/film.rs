//! Every frame a window was given while it was filmed, to look at one after
//! another: what goes wrong for a twentieth of a second is in no picture
//! taken afterwards.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use gui::cpu::{Canvas, Cpu};
use gui::paint::Frame;
use gui::window::Time;

use crate::outside::write_png;
use crate::system;

/// Says in words what is on screen.
type Look = Box<dyn Fn() -> String>;

pub struct Film {
    began: Time,
    look: Look,
    shots: RefCell<Vec<Shot>>,
    last: RefCell<Rc<Frame>>,
    /// The steps taken since the last frame.
    steps: RefCell<Vec<String>>,
}

struct Shot {
    at: Time,
    frame: Frame,
    words: String,
    steps: Vec<String>,
}

/// A frame there for longer was meant to be seen.
const BRIEF: Time = Time::from_millis(250);

/// How a frame stands to the one before it and the one after.
struct Change {
    /// How much of the window is another colour than before, and where.
    part: f64,
    place: [u32; 4],
    /// How much was that way for this one frame only, and no longer than
    /// [`BRIEF`].
    flash: f64,
}

impl Film {
    pub fn new(look: Look) -> Self {
        Self {
            began: system::now(),
            look,
            shots: RefCell::default(),
            last: RefCell::default(),
            steps: RefCell::default(),
        }
    }

    pub fn step(&self, step: &str) {
        self.steps.borrow_mut().push(step.to_owned());
    }

    pub fn take(&self, now: Time, frame: &Rc<Frame>) {
        // In the middle of a turn a window gets its last frame again, and
        // the screen can't be looked at.
        if Rc::ptr_eq(&self.last.replace(frame.clone()), frame) {
            return;
        }
        self.shots.borrow_mut().push(Shot {
            at: now.saturating_sub(self.began),
            frame: Frame::clone(frame),
            words: (self.look)(),
            steps: self.steps.take(),
        });
    }

    /// Writes each frame as a numbered picture with its milliseconds, and
    /// `frames.txt`: what changed from each to the next, in words. Says which
    /// to look at first.
    pub fn cut(self, to: &Path) -> Result<String, String> {
        if to.exists() {
            std::fs::remove_dir_all(to).map_err(|error| error.to_string())?;
        }
        std::fs::create_dir_all(to).map_err(|error| error.to_string())?;
        let shots = self.shots.into_inner();
        let changes = develop(&shots, to)?;
        let (mut log, mut before) = (String::new(), "");
        for (at, (shot, change)) in shots.iter().zip(&changes).enumerate() {
            for step in &shot.steps {
                let _ = writeln!(log, "> {step}");
            }
            let (ms, [x, y, right, bottom]) = (shot.at.as_millis(), change.place);
            let _ = writeln!(
                log,
                "{:04} {ms} ms: {:.2}% changed in [{x},{y} {}x{}], {:.2}% for this frame only",
                at + 1,
                change.part * 100.0,
                right - x,
                bottom - y,
                change.flash * 100.0,
            );
            log += &told_apart(before, &shot.words);
            before = &shot.words;
        }
        std::fs::write(to.join("frames.txt"), log).map_err(|error| error.to_string())?;
        let mut worst: Vec<usize> = (0..shots.len()).collect();
        worst.retain(|&at| changes[at].flash > 0.0002);
        worst.sort_by(|a, b| changes[*b].flash.total_cmp(&changes[*a].flash));
        let mut said = format!("{} frames in {}", shots.len(), to.display());
        for at in worst.into_iter().take(5) {
            let flash = changes[at].flash * 100.0;
            let _ = write!(said, "\n  {:04}: {flash:.2}% for one frame only", at + 1);
        }
        Ok(said)
    }
}

/// Draws the frames, on as many threads as there is work for.
fn develop(shots: &[Shot], to: &Path) -> Result<Vec<Change>, String> {
    let threads = std::thread::available_parallelism().map_or(4, |it| it.get().div_ceil(2));
    let each = shots.len().div_ceil(threads).max(1);
    let parts = (0..shots.len()).step_by(each);
    let parts = parts.map(|from| from..(from + each).min(shots.len()));
    let frames: Vec<(Time, &Frame)> = shots.iter().map(|it| (it.at, &it.frame)).collect();
    let frames = &frames;
    std::thread::scope(|scope| {
        let parts: Vec<_> = parts
            .map(|part| scope.spawn(move || develop_part(frames, part, to)))
            .collect();
        let mut changes = Vec::new();
        for part in parts {
            changes.extend(part.join().map_err(|_| "a frame could not be drawn")??);
        }
        Ok(changes)
    })
}

fn develop_part(
    frames: &[(Time, &Frame)],
    part: Range<usize>,
    to: &Path,
) -> Result<Vec<Change>, String> {
    let mut cpu = Cpu::default();
    let mut draw = |at: usize| frames.get(at).map(|(_, frame)| cpu.draw(frame));
    let mut before = part.start.checked_sub(1).and_then(&mut draw);
    let mut this = draw(part.start);
    let mut changes = Vec::new();
    for at in part {
        let after = draw(at + 1);
        let canvas = this.take().expect("drawn as the one after the last");
        let brief = |next: &&(Time, &Frame)| next.0 - frames[at].0 < BRIEF;
        let brief = frames.get(at + 1).filter(brief).and(after.as_ref());
        changes.push(change(before.as_ref(), &canvas, brief));
        let png = write_png(&canvas.pixels, canvas.width, canvas.height)?;
        let name = format!("{:04}-{}ms.png", at + 1, frames[at].0.as_millis());
        std::fs::write(to.join(name), png).map_err(|error| error.to_string())?;
        (before, this) = (Some(canvas), after);
    }
    Ok(changes)
}

fn change(before: Option<&Canvas>, this: &Canvas, after: Option<&Canvas>) -> Change {
    let mut change = Change {
        part: 0.0,
        place: [0; 4],
        flash: 0.0,
    };
    let same_size = |it: &&Canvas| (it.width, it.height) == (this.width, this.height);
    let Some(before) = before.filter(same_size) else {
        return change;
    };
    let after = after.filter(same_size);
    let (mut other, mut flash) = (0u32, 0u32);
    let mut place = [u32::MAX, u32::MAX, 0, 0];
    let long = this.width as usize * 4;
    for y in 0..this.height as usize {
        let row = y * long..(y + 1) * long;
        let (was, is) = (&before.pixels[row.clone()], &this.pixels[row.clone()]);
        // Most rows are the same, and comparing them whole is quick.
        if was == is {
            continue;
        }
        let next = after.map(|after| &after.pixels[row]);
        for x in 0..this.width as usize {
            let at = x * 4..x * 4 + 4;
            if was[at.clone()] == is[at.clone()] {
                continue;
            }
            other += 1;
            flash += u32::from(next.is_some_and(|next| next[at.clone()] == was[at]));
            let ([left, top, right, bottom], x, y) = (place, x as u32, y as u32);
            place = [left.min(x), top.min(y), right.max(x + 1), bottom.max(y + 1)];
        }
    }
    if other > 0 {
        let whole = f64::from(this.width * this.height);
        change.part = f64::from(other) / whole;
        change.flash = f64::from(flash) / whole;
        change.place = place;
    }
    change
}

/// The lines that are only in one of two screens, and what only moved.
fn told_apart(before: &str, this: &str) -> String {
    let mut lines: BTreeMap<&str, i32> = BTreeMap::new();
    for line in before.lines() {
        *lines.entry(line.trim_start()).or_default() -= 1;
    }
    for line in this.lines() {
        *lines.entry(line.trim_start()).or_default() += 1;
    }
    // A thing is told by its line without its place, which is in brackets
    // after its name.
    let parts = |line: &'_ str| -> Option<(String, String)> {
        let from = line.rfind("\" [")? + 2;
        let to = from + line[from..].find(']')? + 1;
        let thing = format!("{}{}", &line[..from], &line[to..]);
        Some((thing, line[from..to].to_owned()))
    };
    let mut out = String::new();
    let mut gone: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (line, _) in lines.iter().filter(|(_, count)| **count < 0) {
        if let Some((thing, place)) = parts(line) {
            gone.entry(thing).or_default().push(place);
        }
    }
    for (line, _) in lines.iter().filter(|(_, count)| **count > 0) {
        let Some((thing, place)) = parts(line) else {
            continue;
        };
        let was = gone.get_mut(&thing).and_then(Vec::pop);
        let _ = match was {
            Some(was) => writeln!(out, "    moved {thing} {was} to {place}"),
            None => writeln!(out, "    came  {thing} {place}"),
        };
    }
    for (thing, places) in gone {
        for place in places {
            let _ = writeln!(out, "    went  {thing} {place}");
        }
    }
    out
}
