//! What a driver keeps beside a core that has no checkpoint of its own, so
//! a dump the core asks for leaves something that replays: the core's state
//! when the window began, every input stepped since and the state now,
//! rendered as one JSON text. `just repro` steps the core from the start
//! through the inputs and names the first invariant broken.

use serde::Serialize;

/// The inputs a window holds at least, once that many were stepped: a
/// window keeps two halves of this many and starts a new half from the
/// state as it stands when the newer fills, so it costs one clone of the
/// core's state per this many inputs and always reaches back at least this
/// far. Enough for the run-up to a broken invariant on a busy relay, which
/// steps a few inputs per stream.
pub const WINDOW_INPUTS: usize = 256;

#[derive(Clone)]
struct Half<S, I> {
    start: S,
    inputs: Vec<I>,
}

/// A core's recent history: the state its older half began from and every
/// input since. A clone is what a driver holding its core under a lock
/// takes, to render after letting go.
#[derive(Clone)]
pub struct Window<S, I> {
    older: Option<Half<S, I>>,
    newer: Option<Half<S, I>>,
}

impl<S, I> Default for Window<S, I> {
    fn default() -> Self {
        Self {
            older: None,
            newer: None,
        }
    }
}

impl<S: Clone + Serialize, I: Clone + Serialize> Window<S, I> {
    /// Records `input` as it is about to be stepped onto `now`.
    pub fn record(&mut self, now: &S, input: &I) {
        match &mut self.newer {
            Some(half) if half.inputs.len() < WINDOW_INPUTS => half.inputs.push(input.clone()),
            _ => {
                self.older = self.newer.take();
                self.newer = Some(Half {
                    start: now.clone(),
                    inputs: vec![input.clone()],
                });
            }
        }
    }

    /// The text: the core (`relay` or `supervisor`), the build it ran in,
    /// the reason, the state the window began from (null before any input),
    /// each input since and the state now.
    pub fn render(&self, core: &str, build: &str, reason: &str, now: &S) -> String {
        let inputs: Vec<&I> = self
            .older
            .iter()
            .chain(self.newer.iter())
            .flat_map(|half| half.inputs.iter())
            .collect();
        let start = self
            .older
            .as_ref()
            .or(self.newer.as_ref())
            .map(|half| &half.start);
        let window = serde_json::json!({
            "core": core,
            "amux": build,
            "reason": reason,
            "start": start,
            "inputs": inputs,
            "now": now,
        });
        serde_json::to_string_pretty(&window).expect("a core's state writes as JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_reaches_back_at_least_its_inputs_and_starts_where_they_did() {
        let mut window: Window<u64, u64> = Window::default();
        let mut state = 0;
        for input in 1..=(2 * WINDOW_INPUTS as u64 + 10) {
            window.record(&state, &input);
            state += input;
        }
        let text = window.render("test", "a build", "a reason", &state);
        let written: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(written["core"], "test");
        assert_eq!(written["amux"], "a build");
        assert_eq!(written["reason"], "a reason");
        // The older half began at input 257 of 522: the state then was the
        // sum of the 256 before it.
        let start = (1..=WINDOW_INPUTS as u64).sum::<u64>();
        assert_eq!(written["start"], start);
        let inputs: Vec<u64> = serde_json::from_value(written["inputs"].clone()).unwrap();
        assert_eq!(inputs.len(), 266);
        assert_eq!(inputs[0], 257);
        assert_eq!(written["now"], state);
        let replayed =
            start + (WINDOW_INPUTS as u64 + 1..=2 * WINDOW_INPUTS as u64 + 10).sum::<u64>();
        assert_eq!(
            replayed, state,
            "the start plus the inputs is the state now"
        );
    }
}
