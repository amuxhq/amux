//! The test chats the Apple clients' chat benchmarks play, generated from a
//! fixed seed so every run, before a change and after it, measures the same
//! chat.
//!
//! A chat is a list of turns in plain terms (a prompt, the steps the agent
//! takes, the answer and how the turn ended), written as JSON so another
//! generator can stand in for this one: `--fixtures DIR` reads `short.json`,
//! `long.json` and `stream.json` from DIR instead. What a turn looks like
//! follows a real store's numbers (`docs/PERFORMANCE.md`, "The chat
//! benchmarks"): tool output is the bulk of a chat's bytes, a few hundred
//! bytes to tens of kilobytes a call with a mean near 4 KB, and an answer
//! is a couple of kilobytes of markdown.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The seed every chat is dealt from, offset per chat.
pub(crate) const SEED: u64 = 0x5eed_2611;
/// Turns in the long chat, and the work each does.
pub(crate) const LONG_TURNS: usize = 80;
pub(crate) const SHORT_TURNS: usize = 5;
/// Finished turns the streaming chat holds before its live one.
pub(crate) const STREAM_HISTORY: usize = 8;
/// The long chat's failed and stopped turns, counted from 1.
pub(crate) const FAILED_TURN: usize = 37;
pub(crate) const STOPPED_TURN: usize = 58;

/// One chat, oldest turn first.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ChatFixture {
    pub name: String,
    pub seed: u64,
    pub turns: Vec<FixtureTurn>,
    /// A turn still running when the benchmark streams into it: the steps it
    /// has taken already, then what arrives while the reader watches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveTurn>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct FixtureTurn {
    pub prompt: String,
    pub steps: Vec<FixtureStep>,
    /// The final message; none when the turn failed or was stopped first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    pub end: TurnEnd,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FixtureStep {
    Thinking {
        text: String,
    },
    /// A message the agent writes between its calls.
    Message {
        text: String,
    },
    /// A tool call with its output. `tool` is Claude's tool name.
    Call {
        tool: String,
        input: Value,
        output: String,
        #[serde(default)]
        error: bool,
    },
    /// The person steers the running turn: the text reaches it while the
    /// call before this step runs.
    Steer {
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TurnEnd {
    Done,
    /// The provider failed the turn, saying why.
    Failed {
        reason: String,
    },
    /// The person stopped the turn after its last step.
    Stopped,
}

/// The live turn and the stream played into it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct LiveTurn {
    pub prompt: String,
    /// What it has done before the reader starts watching.
    pub steps: Vec<FixtureStep>,
    /// Each measured stretch of streaming, played once its cue is given.
    pub stream: StreamShape,
}

/// Arrivals for one measured stretch: `rate` items a second, a burst of
/// `burst` calls at once every `burst_every_s`, and the answer appended a
/// piece at a time in between.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct StreamShape {
    pub seconds: u64,
    pub rate: u64,
    pub burst: u64,
    pub burst_every_s: u64,
}

pub(crate) fn short() -> ChatFixture {
    let mut dealer = Dealer::new(SEED + 1);
    let turns = (1..=SHORT_TURNS)
        .map(|turn| dealer.turn(turn, 4..=12, None, TurnEnd::Done))
        .collect();
    ChatFixture {
        name: "short".to_owned(),
        seed: SEED + 1,
        turns,
        live: None,
    }
}

pub(crate) fn long() -> ChatFixture {
    let mut dealer = Dealer::new(SEED + 2);
    let turns = (1..=LONG_TURNS)
        .map(|turn| {
            let end = match turn {
                FAILED_TURN => TurnEnd::Failed {
                    reason:
                        "API Error: 529 {\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}"
                            .to_owned(),
                },
                STOPPED_TURN => TurnEnd::Stopped,
                _ => TurnEnd::Done,
            };
            // A steer every thirteen turns, six in all.
            let steer = (turn % 13 == 5).then(|| dealer.steer());
            dealer.turn(turn, 30..=80, steer, end)
        })
        .collect();
    ChatFixture {
        name: "long".to_owned(),
        seed: SEED + 2,
        turns,
        live: None,
    }
}

pub(crate) fn stream() -> ChatFixture {
    let mut dealer = Dealer::new(SEED + 3);
    let turns = (1..=STREAM_HISTORY)
        .map(|turn| dealer.turn(turn, 30..=80, None, TurnEnd::Done))
        .collect();
    let live = dealer.turn(STREAM_HISTORY + 1, 120..=120, None, TurnEnd::Done);
    ChatFixture {
        name: "stream".to_owned(),
        seed: SEED + 3,
        turns,
        live: Some(LiveTurn {
            prompt: live.prompt,
            steps: live.steps,
            stream: StreamShape {
                seconds: 30,
                rate: 10,
                burst: 50,
                burst_every_s: 6,
            },
        }),
    }
}

/// What the stream plays in one second of a stretch: on its beat a burst
/// of calls at once, then calls spaced to the rate with one message among
/// them, the answer growing a piece at a time.
pub(crate) struct StreamSecond {
    pub burst: Vec<FixtureStep>,
    pub paced: Vec<FixtureStep>,
}

pub(crate) fn stream_second(
    shape: &StreamShape,
    stretch: usize,
    second: u64,
    dealer: &mut Dealer,
) -> StreamSecond {
    let n = stretch * 1000 + second as usize;
    let burst = if second % shape.burst_every_s == shape.burst_every_s - 1 {
        (0..shape.burst).map(|_| dealer.call(n)).collect()
    } else {
        Vec::new()
    };
    let mut paced: Vec<FixtureStep> = (1..shape.rate).map(|_| dealer.call(n)).collect();
    paced.push(FixtureStep::Message {
        text: dealer.sentences(1, 3),
    });
    StreamSecond { burst, paced }
}

/// A small deterministic generator (SplitMix64), so every machine deals the
/// same chats without a fixture checked in.
pub(crate) struct Dealer(u64);

impl Dealer {
    pub(crate) fn new(seed: u64) -> Dealer {
        Dealer(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn within(&mut self, range: std::ops::RangeInclusive<usize>) -> usize {
        range.start() + self.below(range.end() - range.start() + 1)
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a>(&mut self, words: &[&'a str]) -> &'a str {
        words[self.below(words.len())]
    }

    /// A size between `low` and `high` bytes, evenly spread on a log scale:
    /// most outputs small, a few large, as real tool output is.
    fn log_size(&mut self, low: usize, high: usize) -> usize {
        let (low, high) = (low as f64, high as f64);
        let fraction = self.below(10_000) as f64 / 10_000.0;
        (low * (high / low).powf(fraction)) as usize
    }

    fn turn(
        &mut self,
        turn: usize,
        calls: std::ops::RangeInclusive<usize>,
        steer: Option<String>,
        end: TurnEnd,
    ) -> FixtureTurn {
        let calls = self.within(calls);
        let messages = self.within(2..=5);
        let message_at: Vec<usize> = (0..messages).map(|_| self.below(calls)).collect();
        let mut steps = Vec::new();
        if self.chance(60) {
            steps.push(FixtureStep::Thinking {
                text: self.sentences(2, 6),
            });
        }
        // A stopped turn is stopped part way, a failed one near its end.
        let taken = match end {
            TurnEnd::Stopped => calls / 2,
            TurnEnd::Failed { .. } => calls * 4 / 5,
            TurnEnd::Done => calls,
        };
        for at in 0..taken {
            if message_at.contains(&at) {
                steps.push(FixtureStep::Message {
                    text: self.sentences(1, 4),
                });
            } else if self.chance(10) {
                steps.push(FixtureStep::Thinking {
                    text: self.sentences(1, 4),
                });
            }
            steps.push(self.call(turn * 100 + at));
            if at == taken / 2
                && let Some(text) = &steer
            {
                steps.push(FixtureStep::Steer { text: text.clone() });
            }
        }
        let answer = (end == TurnEnd::Done).then(|| self.answer(turn));
        FixtureTurn {
            prompt: self.prompt(turn),
            steps,
            answer,
            end,
        }
    }

    fn prompt(&mut self, turn: usize) -> String {
        let mut prompt = format!(
            "{} {} {}",
            self.pick(ASKS),
            self.pick(SUBJECTS),
            self.sentences(0, 2)
        )
        .trim()
        .to_owned();
        // Now and then a person pastes a log under the ask.
        if self.chance(12) {
            let size = self.log_size(1_000, 3_000);
            prompt.push_str("\n\n```\n");
            prompt.push_str(&self.log_lines(turn, size));
            prompt.push_str("\n```");
        }
        prompt
    }

    fn steer(&mut self) -> String {
        format!(
            "{} {}",
            self.pick(STEERS),
            self.pick(SUBJECTS).trim_end_matches('.')
        )
    }

    pub(crate) fn call(&mut self, n: usize) -> FixtureStep {
        let file = format!("crates/{}/src/{}.rs", self.pick(CRATES), self.pick(MODULES));
        let draw = self.below(100);
        let (tool, input, output, error) = if draw < 35 {
            let size = self.log_size(200, 20_000);
            (
                "Read",
                json!({ "file_path": file }),
                self.code(n, size),
                false,
            )
        } else if draw < 50 {
            let size = self.log_size(200, 8_000);
            let needle = self.pick(IDENTIFIERS);
            (
                "Grep",
                json!({ "pattern": needle, "path": "crates", "output_mode": "content" }),
                self.matches(needle, size),
                false,
            )
        } else if draw < 55 {
            let size = self.log_size(200, 2_000);
            (
                "Glob",
                json!({ "pattern": format!("crates/{}/**/*.rs", self.pick(CRATES)) }),
                self.paths(size),
                false,
            )
        } else if draw < 85 {
            let size = self.log_size(200, 20_000);
            let error = self.chance(10);
            let (command, description) = self.command();
            (
                "Bash",
                json!({ "command": command, "description": description }),
                self.log_lines(n, size)
                    + if error {
                        "\nerror: test failed, to rerun pass `--lib`"
                    } else {
                        ""
                    },
                error,
            )
        } else if draw < 97 {
            let old = self.pick(IDENTIFIERS);
            let new = self.pick(IDENTIFIERS);
            (
                "Edit",
                json!({
                    "file_path": file,
                    "old_string": format!("let {old} = {n};"),
                    "new_string": format!("let {new} = {};", n + 1),
                }),
                format!("The file {file} has been updated successfully."),
                false,
            )
        } else {
            let size = self.log_size(500, 6_000);
            (
                "WebFetch",
                json!({
                    "url": format!("https://docs.rs/{}/latest/", self.pick(CRATES)),
                    "prompt": "What does the crate say about cancellation?",
                }),
                self.paragraphs(size),
                false,
            )
        };
        FixtureStep::Call {
            tool: tool.to_owned(),
            input,
            output,
            error,
        }
    }

    fn command(&mut self) -> (String, String) {
        let krate = self.pick(CRATES);
        match self.below(5) {
            0 => (
                format!("cargo test -p {krate} --lib 2>&1 | tail -80"),
                format!("Run the {krate} unit tests"),
            ),
            1 => (
                format!("cargo clippy -p {krate} --all-targets -- -D warnings"),
                format!("Lint {krate}"),
            ),
            2 => (
                format!("git log --oneline -20 -- crates/{krate}"),
                format!("Recent history of {krate}"),
            ),
            3 => (
                format!("rg -n '{}' crates/{krate}", self.pick(IDENTIFIERS)),
                "Find the callers".to_owned(),
            ),
            _ => (
                format!("just test {krate}"),
                format!("Run {krate}'s tests through just"),
            ),
        }
    }

    fn code(&mut self, n: usize, size: usize) -> String {
        let mut out = String::new();
        let mut line = 1;
        while out.len() < size {
            let text = match self.below(6) {
                0 => format!(
                    "fn {}_{n}(cursor: u64) -> Result<()> {{",
                    self.pick(IDENTIFIERS)
                ),
                1 => format!(
                    "    let {} = journal.read(cursor + {line})?;",
                    self.pick(IDENTIFIERS)
                ),
                2 => "    }".to_owned(),
                3 => format!("    // {}", self.sentences(1, 1)),
                4 => format!(
                    "    if {}.is_empty() {{ return Ok(()); }}",
                    self.pick(IDENTIFIERS)
                ),
                _ => format!("    self.{}.push({line});", self.pick(IDENTIFIERS)),
            };
            out.push_str(&format!("{line:>6}\t{text}\n"));
            line += 1;
        }
        out
    }

    fn matches(&mut self, needle: &str, size: usize) -> String {
        let mut out = String::new();
        while out.len() < size {
            out.push_str(&format!(
                "crates/{}/src/{}.rs:{}:    let {needle} = {}.{}();\n",
                self.pick(CRATES),
                self.pick(MODULES),
                self.within(1..=900),
                self.pick(IDENTIFIERS),
                self.pick(IDENTIFIERS),
            ));
        }
        out
    }

    fn paths(&mut self, size: usize) -> String {
        let mut out = String::new();
        while out.len() < size {
            out.push_str(&format!(
                "crates/{}/src/{}.rs\n",
                self.pick(CRATES),
                self.pick(MODULES)
            ));
        }
        out
    }

    fn log_lines(&mut self, n: usize, size: usize) -> String {
        let mut out = String::new();
        let mut at = 1;
        while out.len() < size {
            let line = match self.below(4) {
                0 => format!(
                    "test {}::{}_{n}_{at} ... ok",
                    self.pick(MODULES),
                    self.pick(IDENTIFIERS)
                ),
                1 => format!(
                    "   Compiling {} v0.1.0 (/src/crates/{})",
                    self.pick(CRATES),
                    self.pick(CRATES)
                ),
                2 => format!(
                    "2026-11-30T03:{:02}:{:02}Z DEBUG {}: {}",
                    at % 60,
                    (at * 7) % 60,
                    self.pick(MODULES),
                    self.sentences(1, 1)
                ),
                _ => format!(
                    "test {}::{}_{n}_{at} ... ok",
                    self.pick(CRATES),
                    self.pick(IDENTIFIERS)
                ),
            };
            out.push_str(&line);
            out.push('\n');
            at += 1;
        }
        out.trim_end().to_owned()
    }

    fn paragraphs(&mut self, size: usize) -> String {
        let mut out = String::new();
        while out.len() < size {
            out.push_str(&self.sentences(3, 6));
            out.push_str("\n\n");
        }
        out.trim_end().to_owned()
    }

    /// Between `low` and `high` sentences of plain engineering prose.
    pub(crate) fn sentences(&mut self, low: usize, high: usize) -> String {
        let count = self.within(low..=high);
        (0..count)
            .map(|_| {
                format!(
                    "The {} in `{}` {} {}.",
                    self.pick(NOUNS),
                    self.pick(IDENTIFIERS),
                    self.pick(VERBS),
                    self.pick(ENDINGS)
                )
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// An answer of half a kilobyte to four: a heading, prose, a list,
    /// often a code block and sometimes a table.
    fn answer(&mut self, turn: usize) -> String {
        let size = self.log_size(500, 4_000);
        let mut out = format!("## {} (turn {turn})\n\n", self.pick(HEADINGS));
        out.push_str(&self.sentences(2, 4));
        out.push_str("\n\n");
        for _ in 0..self.within(2..=5) {
            out.push_str(&format!("- {}\n", self.sentences(1, 1)));
        }
        if self.chance(70) {
            out.push_str("\n```rust\n");
            let budget = (size.saturating_sub(out.len())).clamp(120, 1_600);
            let mut code = String::new();
            while code.len() < budget {
                code.push_str(&format!(
                    "let {} = {}.{}(cursor)?;\n",
                    self.pick(IDENTIFIERS),
                    self.pick(IDENTIFIERS),
                    self.pick(IDENTIFIERS)
                ));
            }
            out.push_str(&code);
            out.push_str("```\n");
        }
        if self.chance(30) {
            out.push_str("\n| Check | Before | After |\n| --- | --- | --- |\n");
            for _ in 0..self.within(2..=5) {
                out.push_str(&format!(
                    "| {} | {} ms | {} ms |\n",
                    self.pick(IDENTIFIERS),
                    self.within(5..=90),
                    self.within(2..=60)
                ));
            }
        }
        while out.len() < size {
            out.push('\n');
            out.push_str(&self.sentences(2, 5));
            out.push('\n');
        }
        out
    }
}

const ASKS: &[&str] = &[
    "Look into why",
    "Fix",
    "Find out whether",
    "Refactor so that",
    "Write tests proving",
    "Measure how",
    "Explain why",
    "Make sure",
];

const SUBJECTS: &[&str] = &[
    "the journal drops a frame when the batch commits before the fan-out.",
    "the relay link reconnects twice after a path change.",
    "the chat's tail is read twice when a client resubscribes.",
    "the store's migration keeps every column it added.",
    "the agent's queued prompt survives a daemon restart.",
    "the pairing code expires after five minutes and not before.",
    "the fleet row shows the running command's description.",
    "a long tool output is trimmed to its tail on every client.",
    "the review page keeps its scroll position across rounds.",
    "the supervisor hands over to the release it installed.",
];

const STEERS: &[&str] = &[
    "Actually, skip the docs for now and focus on",
    "Wait, before that, check",
    "Also keep in mind",
    "Use the existing helper instead; it already covers",
];

const CRATES: &[&str] = &[
    "node",
    "store",
    "journal",
    "wire",
    "interpret",
    "link-layer",
    "client",
    "app-runtime",
    "ui-view",
    "tui",
    "agent",
    "relay-core",
    "settings",
    "provider-fakes",
];

const MODULES: &[&str] = &[
    "runtime",
    "session",
    "replica",
    "catch_up",
    "frame",
    "cursor",
    "fold",
    "outline",
    "paging",
    "subscribe",
    "batch",
    "ingest",
    "fan_out",
    "channel",
    "handshake",
    "inventory",
];

const IDENTIFIERS: &[&str] = &[
    "cursor",
    "frame",
    "batch",
    "revision",
    "journal",
    "boundary",
    "replica",
    "subscriber",
    "pending",
    "window",
    "outline",
    "entry",
    "tail",
    "head",
    "budget",
    "generation",
    "ledger",
];

const NOUNS: &[&str] = &[
    "batch",
    "subscriber",
    "boundary check",
    "cursor",
    "catch-up",
    "replica block",
    "fold",
    "page request",
    "retry",
    "handshake",
];

const VERBS: &[&str] = &[
    "now advances",
    "already holds",
    "is read once",
    "no longer races",
    "still waits",
    "is committed",
    "falls back",
    "keeps its place",
];

const ENDINGS: &[&str] = &[
    "past the whole frame",
    "before the fan-out runs",
    "after the store has the revision",
    "for every subscriber at once",
    "when the link comes back",
    "without a second round trip",
    "at the page's boundary",
    "under the lock for at most 6 ms",
];

const HEADINGS: &[&str] = &[
    "What changed",
    "Summary",
    "The fix",
    "Findings",
    "Where it stands",
    "Result",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chats_are_the_same_every_time() {
        let a = serde_json::to_string(&long()).unwrap();
        let b = serde_json::to_string(&long()).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn the_long_chat_has_the_shape_the_benchmarks_describe() {
        let long = long();
        assert_eq!(long.turns.len(), LONG_TURNS);
        let calls = |turn: &FixtureTurn| {
            turn.steps
                .iter()
                .filter(|step| matches!(step, FixtureStep::Call { .. }))
                .count()
        };
        for turn in &long.turns {
            if turn.end == TurnEnd::Done {
                assert!((30..=80).contains(&calls(turn)), "{}", calls(turn));
                let answer = turn.answer.as_ref().unwrap();
                assert!((500..=6_000).contains(&answer.len()), "{}", answer.len());
            }
        }
        let steers = long
            .turns
            .iter()
            .flat_map(|turn| &turn.steps)
            .filter(|step| matches!(step, FixtureStep::Steer { .. }))
            .count();
        assert_eq!(steers, 6);
        assert!(matches!(
            long.turns[FAILED_TURN - 1].end,
            TurnEnd::Failed { .. }
        ));
        assert_eq!(long.turns[STOPPED_TURN - 1].end, TurnEnd::Stopped);
        let outputs: Vec<usize> = long
            .turns
            .iter()
            .flat_map(|turn| &turn.steps)
            .filter_map(|step| match step {
                FixtureStep::Call { output, .. } => Some(output.len()),
                _ => None,
            })
            .collect();
        let mean = outputs.iter().sum::<usize>() / outputs.len();
        assert!((2_000..=6_000).contains(&mean), "mean output {mean} B");
        assert!(outputs.iter().all(|&size| size <= 21_000));
    }

    #[test]
    fn a_fixture_reads_back_as_written() {
        let short = short();
        let text = serde_json::to_string(&short).unwrap();
        let read: ChatFixture = serde_json::from_str(&text).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), text);
    }
}
