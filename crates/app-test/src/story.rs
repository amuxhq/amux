//! What happened in a test, in order, for the person reading its failure.

use std::cell::RefCell;
use std::rc::Rc;

use app_core::kit::Ms;

use crate::START;

/// Who did it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// The person using the app, or the platform under it.
    Person,
    /// The app, by its own clock.
    App,
    /// What carries its calls: a hold, a cut, the clock.
    World,
    /// A daemon or an agent.
    Host,
}

struct Line {
    at: Ms,
    who: Who,
    /// Put into words only if the test fails: most do not, and saying what
    /// a step did costs more than the step.
    what: Box<dyn Fn() -> String>,
}

/// Shared by everything one test runs, so their lines are in one order.
#[derive(Clone, Default)]
pub struct Story(Rc<RefCell<Vec<Line>>>);

impl Story {
    pub fn say(&self, at: Ms, who: Who, what: impl Fn() -> String + 'static) {
        self.0.borrow_mut().push(Line {
            at,
            who,
            what: Box::new(what),
        });
    }

    /// Everything that happened, a line each.
    pub fn lines(&self) -> Vec<String> {
        let lines = self.0.borrow();
        lines
            .iter()
            .enumerate()
            .map(|(number, Line { at, who, what })| {
                let who = format!("{who:?}").to_uppercase();
                format!("#{number:<4} {:>7} ms  {who:<6}  {}", at - START, what())
            })
            .collect()
    }

    /// The end of it, each line cut to what a terminal shows.
    pub fn tell(&self) {
        const SHOWN: usize = 80;
        let lines = self.lines();
        let from = lines.len().saturating_sub(SHOWN);
        eprintln!("what happened (the last {SHOWN} lines):");
        for line in &lines[from..] {
            let line: String = line.chars().take(300).collect();
            eprintln!(" {line}");
        }
    }
}
