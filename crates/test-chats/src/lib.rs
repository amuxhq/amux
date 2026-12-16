//! The chats the benchmarks play into every client.
//!
//! A chat is generated from a fixed seed, so every client measures the same
//! rows and two runs measure the same work: a short chat of five turns, a
//! long one of eighty, a streaming turn that arrives at a reader's pace,
//! and the heavy turns a copy catches up on. Its shape follows the per-turn
//! numbers of real stores (`docs/PERFORMANCE.md`, "The chat benchmarks"):
//! each turn a prompt, 30 to 80 tool calls whose outputs run from a few
//! hundred bytes to 20 KB with most near a kilobyte, thinking before most
//! calls, a few messages in between and an answer of half a kilobyte to
//! four; some turns steered, one failed and one stopped.
//!
//! A chat is plain data ([`Chat`] serialises as it is, for the net's
//! `PlayChat` and for a reader), and [`Chat::steps`] turns it into the
//! script a fake provider plays, with a gate wherever a person acts mid-turn
//! so a player can act at the same point every run. Every turn carries a
//! mark, words in the last thing it shows, so a player or a client's
//! benchmark can tell from what it receives or draws that the turn landed,
//! without knowing how any build represents a turn.

pub mod bench;

use provider_script::{Outcome, Step, Tool, ToolClass};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The seed every benchmark chat is generated from.
pub const SEED: u64 = 0x7475_726e_7301;
/// Turns in the short chat.
pub const SHORT_TURNS: usize = 5;
/// Turns in the long chat.
pub const LONG_TURNS: usize = 80;
/// The heavy turns a copy catches up on after the long chat: the long
/// generator's next three, so they are its shape.
pub const CATCH_UP_TURNS: usize = 3;
/// The long chat's turns that end otherwise than done: one failed, one
/// stopped by the person. Fixed rather than drawn, so a shorter chat is
/// exactly a prefix of a longer one.
pub const FAILED_TURN: usize = 37;
pub const STOPPED_TURN: usize = 58;
/// How long the streaming turn streams, its steady rate and its bursts.
pub const STREAM_SECONDS: usize = 30;
pub const STREAM_ITEMS_PER_SECOND: usize = 10;
pub const STREAM_BURST: usize = 50;
/// Every fifth second is a burst rather than the steady rate.
pub const STREAM_BURST_EVERY: usize = 5;
/// The pause between a streamed message's pieces, set on the script.
pub const STREAM_CHUNK_MS: u64 = 40;
/// What each completed turn says it took, so a client draws a realistic
/// duration ("Worked for 1m 31s").
pub const TURN_MS: u64 = 91_000;

/// A chat: its turns in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    pub name: String,
    pub seed: u64,
    pub turns: Vec<Turn>,
}

/// One turn: what the person asked, what the agent did, and how it ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub prompt: String,
    pub items: Vec<Item>,
    pub end: End,
    /// Words in the last thing the turn shows (the answer's last line, the
    /// failure's reason, or the message before the stop), unique in the
    /// chat.
    pub mark: String,
}

/// One thing the agent did, or the person said, inside a turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Item {
    Thinking {
        text: String,
    },
    /// A message from the agent, in the pieces it streams in; the text is
    /// their concatenation. A turn's last message is its answer.
    Text {
        chunks: Vec<String>,
    },
    /// A tool call and its result.
    Tool {
        name: String,
        input: Value,
        output: String,
        #[serde(default)]
        error: bool,
    },
    /// The person steers the running turn with this message, sent once the
    /// agent has shown the message whose text holds `after`; the agent takes
    /// it at its next tool call.
    Steer {
        text: String,
        after: String,
    },
    /// The agent is busy this long before its next item: the streaming
    /// turn's pace.
    Pause {
        ms: u64,
    },
}

/// How a turn ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum End {
    Done,
    /// The provider failed the turn with this reason.
    Failed {
        reason: String,
    },
    /// The person stopped it after its last item.
    Stopped,
}

impl Item {
    /// The words the item carries, for sizes.
    pub fn bytes(&self) -> usize {
        match self {
            Item::Thinking { text } => text.len(),
            Item::Text { chunks } => chunks.iter().map(String::len).sum(),
            Item::Tool { input, output, .. } => input.to_string().len() + output.len(),
            Item::Steer { text, .. } => text.len(),
            Item::Pause { .. } => 0,
        }
    }
}

impl Turn {
    /// Things the turn shows a reader: the prompt and every item but a
    /// pause.
    pub fn items_shown(&self) -> usize {
        1 + self
            .items
            .iter()
            .filter(|item| !matches!(item, Item::Pause { .. }))
            .count()
    }

    pub fn bytes(&self) -> usize {
        self.prompt.len() + self.items.iter().map(Item::bytes).sum::<usize>()
    }

    pub fn tool_calls(&self) -> usize {
        self.items
            .iter()
            .filter(|item| matches!(item, Item::Tool { .. }))
            .count()
    }
}

impl Chat {
    /// The total of [`Turn::items_shown`]: the chat's size in the terms
    /// every build shares.
    pub fn items(&self) -> usize {
        self.turns.iter().map(Turn::items_shown).sum()
    }

    pub fn bytes(&self) -> usize {
        self.turns.iter().map(Turn::bytes).sum()
    }

    /// The same chat cut to its first `turns` turns.
    pub fn prefix(&self, name: &str, turns: usize) -> Chat {
        Chat {
            name: name.to_owned(),
            seed: self.seed,
            turns: self.turns[..turns.min(self.turns.len())].to_vec(),
        }
    }

    /// The script steps a fake provider plays these turns from, each
    /// turn's steps followed by how it ends. A steer waits at the gate
    /// [`steer_gate`] names, so the player sends it at the same point every
    /// run; a stopped turn waits at [`stop_gate`], which never opens, until
    /// the player interrupts it, and the fake skips to its end. Gates are relative names: the net resolves
    /// them into its gates folder.
    pub fn steps(&self, gates: &str) -> Vec<Step> {
        self.steps_from(gates, 0)
    }

    /// [`Chat::steps`] for turns numbered from `first`, so a chat played in
    /// parts names the same gates its player opens.
    pub fn steps_from(&self, gates: &str, first: usize) -> Vec<Step> {
        let mut steps = Vec::new();
        for (at, turn) in self.turns.iter().enumerate() {
            let number = first + at;
            for item in &turn.items {
                steps.push(match item {
                    Item::Thinking { text } => Step::Thinking { text: text.clone() },
                    Item::Text { chunks } => Step::Text {
                        chunks: chunks.clone(),
                    },
                    Item::Tool {
                        name,
                        input,
                        output,
                        error,
                    } => Step::Tool(Tool {
                        name: Some(name.clone()),
                        class: class_of(name),
                        input: Some(input.clone()),
                        outcome: Outcome {
                            output: output.clone(),
                            error: *error,
                            pieces: None,
                            ms: None,
                        },
                        wait_for: None,
                    }),
                    Item::Steer { .. } => Step::WaitFor {
                        path: steer_gate(gates, number).into(),
                    },
                    Item::Pause { ms } => Step::Pause { ms: *ms },
                });
            }
            match &turn.end {
                End::Done => steps.push(Step::TurnEnd),
                End::Failed { reason } => steps.push(Step::AuthFailed {
                    message: reason.clone(),
                }),
                // Interrupted at the gate, the fake skips to the turn's end,
                // so the next turn starts at its own steps.
                End::Stopped => steps.extend([
                    Step::WaitFor {
                        path: stop_gate(gates, number).into(),
                    },
                    Step::TurnEnd,
                ]),
            }
        }
        steps
    }
}

/// The script of an agent that plays `parts` in order, its gates named
/// `gates` (the agent's name, as the player opens them), each part's turns
/// numbered on from the last part's, with the pace the streaming turn and a
/// turn's drawn duration want.
pub fn script(gates: &str, parts: &[Chat]) -> provider_script::Script {
    let mut steps = Vec::new();
    let mut first = 0;
    for part in parts {
        steps.extend(part.steps_from(gates, first));
        first += part.turns.len();
    }
    provider_script::Script {
        steps,
        chunk_ms: STREAM_CHUNK_MS,
        turn_ms: Some(TURN_MS),
        ..provider_script::Script::default()
    }
}

/// The gate turn `turn`'s steer waits at.
pub fn steer_gate(gates: &str, turn: usize) -> String {
    format!("{gates}-steer-{turn}")
}

/// The gate a stopped turn waits at until it is interrupted.
pub fn stop_gate(gates: &str, turn: usize) -> String {
    format!("{gates}-stop-{turn}")
}

fn class_of(tool: &str) -> ToolClass {
    match tool {
        "Read" | "Grep" | "Glob" => ToolClass::Exploration,
        _ => ToolClass::Consequential,
    }
}

/// The short chat.
pub fn short() -> Chat {
    generate("short", SEED, SHORT_TURNS)
}

/// The long chat.
pub fn long() -> Chat {
    generate("long", SEED, LONG_TURNS)
}

/// The three heavy turns a copy catches up on, the long chat's next.
pub fn catch_up() -> Chat {
    let turns = (LONG_TURNS..LONG_TURNS + CATCH_UP_TURNS)
        .map(|at| turn(SEED, at))
        .collect();
    Chat {
        name: "catch-up".to_owned(),
        seed: SEED,
        turns,
    }
}

/// `turns` turns generated from `seed`. Each turn is drawn from its own
/// stream of the seed, so a shorter chat is a prefix of a longer one.
pub fn generate(name: &str, seed: u64, turns: usize) -> Chat {
    Chat {
        name: name.to_owned(),
        seed,
        turns: (0..turns).map(|at| turn(seed, at)).collect(),
    }
}

/// The streaming turn: [`STREAM_SECONDS`] of tool calls, thinking and
/// messages streamed in pieces, at [`STREAM_ITEMS_PER_SECOND`] with a burst
/// of [`STREAM_BURST`] every [`STREAM_BURST_EVERY`] seconds, then an answer.
pub fn stream() -> Turn {
    stream_ending("The stream ends here.")
}

/// The streaming turn, its answer ending in `mark`: the same stream again,
/// told apart from the first by where it ends.
pub fn stream_ending(mark: &str) -> Turn {
    let mut rng = Rng::new(SEED ^ 0x5354_5245_414d);
    let mut items = Vec::new();
    let pause = 1_000 / STREAM_ITEMS_PER_SECOND as u64;
    let mut call = 0usize;
    for second in 0..STREAM_SECONDS {
        let burst = second % STREAM_BURST_EVERY == STREAM_BURST_EVERY - 1;
        let count = if burst {
            STREAM_BURST
        } else {
            STREAM_ITEMS_PER_SECOND
        };
        for at in 0..count {
            if !burst {
                items.push(Item::Pause { ms: pause });
            }
            // A message every third second, streamed in pieces: the answer
            // text appending as the reader watches.
            if !burst && at == 0 && second % 3 == 1 {
                let text = prose(&mut rng, 300, 900);
                items.push(Item::Text {
                    chunks: pieces(&text, 12),
                });
            } else if rng.below(5) == 0 {
                items.push(Item::Thinking {
                    text: sentence_run(&mut rng, 60, 300),
                });
            } else {
                call += 1;
                items.push(tool(&mut rng, 9_000 + call, 200, 5_000));
            }
        }
    }
    let mark = mark.to_owned();
    let answer = format!("{}\n\n{mark}", prose(&mut rng, 600, 1_500));
    items.push(Item::Text {
        chunks: pieces(&answer, 20),
    });
    Turn {
        prompt: "Keep going on the ingest work and report as you go.".to_owned(),
        items,
        end: End::Done,
        mark,
    }
}

fn turn(seed: u64, at: usize) -> Turn {
    let mut rng = Rng::new(seed ^ (at as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let number = at + 1;
    let length = log_normal(&mut rng, 200.0, 1.0, 60, 1_500);
    let prompt = format!("Turn {number}. {}", sentence_run(&mut rng, length, length));
    let calls = 30 + rng.below(51) as usize;
    // A few messages between the calls, at drawn positions.
    let messages = 2 + rng.below(4) as usize;
    let mut message_at: Vec<usize> = (0..messages)
        .map(|_| 1 + rng.below(calls as u64 - 1) as usize)
        .collect();
    message_at.sort_unstable();
    message_at.dedup();
    let end = if at == FAILED_TURN {
        End::Failed {
            reason: format!("API Error: 529 the model is overloaded (turn {number})"),
        }
    } else if at == STOPPED_TURN {
        End::Stopped
    } else {
        End::Done
    };
    // About one turn in eight is steered, after one of its messages.
    let steered = matches!(end, End::Done) && at > 0 && rng.below(8) == 0;
    let steer_after = steered.then(|| message_at[rng.below(message_at.len() as u64) as usize]);
    let mut items = Vec::new();
    let mut message = 0;
    for call in 0..calls {
        if message_at.contains(&call) {
            message += 1;
            let token = format!("(checkpoint {number}.{message})");
            let text = format!("{} {token}", prose(&mut rng, 100, 600));
            items.push(Item::Text { chunks: vec![text] });
            if steer_after == Some(call) {
                items.push(Item::Steer {
                    text: format!(
                        "While you're there, {}",
                        sentence_run(&mut rng, 40, 160).to_lowercase()
                    ),
                    after: token,
                });
            }
        }
        // Thinking before most calls, as a real store holds it.
        if rng.below(10) < 6 {
            items.push(Item::Thinking {
                text: sentence_run(&mut rng, 50, 400),
            });
        }
        items.push(tool(&mut rng, number * 100 + call, 200, 20_000));
    }
    let mark = match &end {
        End::Done => {
            let mark = format!("Answer {number} ends here.");
            let answer = format!("{}\n\n{mark}", answer(&mut rng, number));
            items.push(Item::Text {
                chunks: vec![answer],
            });
            mark
        }
        End::Failed { reason } => reason.clone(),
        End::Stopped => {
            let mark = format!("(stopping at {number})");
            items.push(Item::Text {
                chunks: vec![format!("{} {mark}", prose(&mut rng, 100, 300))],
            });
            mark
        }
    };
    Turn {
        prompt,
        items,
        end,
        mark,
    }
}

/// A tool call of a drawn kind with an output of a drawn size: most near a
/// kilobyte, one in a hundred near `max`.
fn tool(rng: &mut Rng, id: usize, min: usize, max: usize) -> Item {
    let size = log_normal(rng, 1_200.0, 1.2, min, max);
    let draw = rng.below(100);
    let module = format!("crates/{}/src/{}.rs", pick(rng, CRATES), pick(rng, MODULES));
    let (name, input, output, error) = if draw < 28 {
        (
            "Read",
            json!({ "file_path": module }),
            numbered_lines(rng, size),
            false,
        )
    } else if draw < 58 {
        let command = pick(rng, COMMANDS).replace("{crate}", pick(rng, CRATES));
        let mut input = json!({ "command": command });
        if rng.below(10) < 6 {
            input["description"] = json!(pick(rng, DESCRIPTIONS));
        }
        let error = rng.below(25) == 0;
        ("Bash", input, log_lines(rng, size, id, error), error)
    } else if draw < 72 {
        let needle = pick(rng, WORDS);
        (
            "Grep",
            json!({ "pattern": needle, "path": "crates" }),
            grep_lines(rng, size, needle),
            false,
        )
    } else if draw < 90 {
        let old = sentence_run(rng, 20, 120);
        let new = sentence_run(rng, 20, 160);
        (
            "Edit",
            json!({ "file_path": module, "old_string": old, "new_string": new }),
            "The file has been updated successfully.".to_owned(),
            false,
        )
    } else if draw < 95 {
        (
            "Glob",
            json!({ "pattern": format!("crates/{}/**/*.rs", pick(rng, CRATES)) }),
            path_lines(rng, size.min(4_000)),
            false,
        )
    } else {
        (
            "Write",
            json!({ "file_path": module, "content": numbered_lines(rng, size.min(6_000)) }),
            format!("File created successfully at: {module}"),
            false,
        )
    };
    Item::Tool {
        name: name.to_owned(),
        input,
        output,
        error,
    }
}

fn answer(rng: &mut Rng, number: usize) -> String {
    let target = log_normal(rng, 1_900.0, 0.6, 500, 3_400);
    let mut text = format!("## What changed in turn {number}\n\n");
    while text.len() < target {
        match rng.below(4) {
            0 => {
                for _ in 0..2 + rng.below(3) {
                    text.push_str(&format!("- {}\n", sentence_run(rng, 30, 120)));
                }
                text.push('\n');
            }
            1 => text.push_str(&format!(
                "The change is in `{}`: {}\n\n",
                format_args!("crates/{}/src/{}.rs", pick(rng, CRATES), pick(rng, MODULES)),
                sentence_run(rng, 60, 240)
            )),
            _ => {
                text.push_str(&prose(rng, 150, 500));
                text.push_str("\n\n");
            }
        }
    }
    text.trim_end().to_owned()
}

/// Sentences of the vocabulary's words, at least `min` bytes and about
/// `max` at most.
fn prose(rng: &mut Rng, min: usize, max: usize) -> String {
    let target = min + rng.below((max - min) as u64 + 1) as usize;
    sentence_run(rng, target, target)
}

fn sentence_run(rng: &mut Rng, min: usize, max: usize) -> String {
    let target = if max > min {
        min + rng.below((max - min) as u64) as usize
    } else {
        min
    };
    let mut text = String::new();
    while text.len() < target {
        if !text.is_empty() {
            text.push(' ');
        }
        let words = 6 + rng.below(10) as usize;
        for at in 0..words {
            let word = pick(rng, WORDS);
            if at == 0 {
                let mut chars = word.chars();
                if let Some(first) = chars.next() {
                    text.extend(first.to_uppercase());
                    text.push_str(chars.as_str());
                }
            } else {
                text.push(' ');
                if rng.below(12) == 0 {
                    text.push('`');
                    text.push_str(pick(rng, IDENTIFIERS));
                    text.push('`');
                } else {
                    text.push_str(word);
                }
            }
        }
        text.push('.');
    }
    text
}

fn numbered_lines(rng: &mut Rng, size: usize) -> String {
    let mut text = String::with_capacity(size + 80);
    let mut line = 1 + rng.below(400) as usize;
    while text.len() < size {
        let ident = pick(rng, IDENTIFIERS);
        let body = match rng.below(5) {
            0 => format!("fn {ident}(&self) -> Result<(), Error> {{"),
            1 => format!("    let {ident} = self.{}.clone();", pick(rng, IDENTIFIERS)),
            2 => format!("    // {}", sentence_run(rng, 20, 70)),
            3 => "    }".to_owned(),
            _ => format!(
                "    {ident}.{}({});",
                pick(rng, IDENTIFIERS),
                pick(rng, IDENTIFIERS)
            ),
        };
        text.push_str(&format!("{line:>6}\t{body}\n"));
        line += 1;
    }
    text
}

fn log_lines(rng: &mut Rng, size: usize, id: usize, error: bool) -> String {
    let mut text = String::with_capacity(size + 80);
    let mut at = 0;
    while text.len() < size {
        at += 1;
        let line = match rng.below(3) {
            0 => format!(
                "   Compiling {} v0.1.0 (/work/crates/{})\n",
                pick(rng, CRATES),
                pick(rng, CRATES)
            ),
            1 => format!(
                "test {}::{}_{at} ... ok\n",
                pick(rng, MODULES),
                pick(rng, IDENTIFIERS)
            ),
            _ => format!(
                "    PASS [   0.{:03}s] {} {}::{}\n",
                rng.below(1000),
                pick(rng, CRATES),
                pick(rng, MODULES),
                pick(rng, IDENTIFIERS)
            ),
        };
        text.push_str(&line);
    }
    if error {
        text.push_str(&format!(
            "error[E0308]: mismatched types in call {id}\nerror: could not compile due to 1 previous error\n"
        ));
    }
    text
}

fn grep_lines(rng: &mut Rng, size: usize, needle: &str) -> String {
    let mut text = String::with_capacity(size + 80);
    while text.len() < size {
        text.push_str(&format!(
            "crates/{}/src/{}.rs:{}:    let {needle} = {};\n",
            pick(rng, CRATES),
            pick(rng, MODULES),
            1 + rng.below(900),
            pick(rng, IDENTIFIERS)
        ));
    }
    text
}

fn path_lines(rng: &mut Rng, size: usize) -> String {
    let mut text = String::new();
    while text.len() < size {
        text.push_str(&format!(
            "crates/{}/src/{}.rs\n",
            pick(rng, CRATES),
            pick(rng, MODULES)
        ));
    }
    text
}

/// `text` in about `count` pieces cut at character boundaries.
fn pieces(text: &str, count: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let size = chars.len().div_ceil(count.max(1)).max(1);
    chars
        .chunks(size)
        .map(|piece| piece.iter().collect())
        .collect()
}

fn pick<'a>(rng: &mut Rng, from: &[&'a str]) -> &'a str {
    from[rng.below(from.len() as u64) as usize]
}

/// A log-normal draw around `median`, clamped to `min..=max`.
fn log_normal(rng: &mut Rng, median: f64, sigma: f64, min: usize, max: usize) -> usize {
    let value = median * (sigma * rng.normal()).exp();
    (value as usize).clamp(min, max)
}

/// A small deterministic generator (SplitMix64), so every platform draws
/// the same chat from the same seed.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    /// A uniform draw in (0, 1).
    fn unit(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }

    /// A standard normal draw (Box-Muller).
    fn normal(&mut self) -> f64 {
        let (a, b) = (self.unit(), self.unit());
        (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    }
}

const CRATES: &[&str] = &[
    "node",
    "store",
    "journal",
    "interpret",
    "link-layer",
    "client",
    "ui-view",
    "ui-state",
    "tui",
    "wire",
    "agent",
    "relay-core",
];

const MODULES: &[&str] = &[
    "lib", "runtime", "session", "ingest", "catch_up", "replica", "outline", "items", "render",
    "feed", "fold", "paging", "codec", "links", "budget", "queue",
];

const IDENTIFIERS: &[&str] = &[
    "revision",
    "cursor",
    "tail",
    "batch",
    "subscriber",
    "snapshot",
    "boundary",
    "frame",
    "row_key",
    "outline",
    "entries",
    "window",
    "budget",
    "replica",
    "origin",
    "turn_id",
    "opener",
    "answer",
    "steer",
    "queue",
    "phase",
    "journal_end",
    "ingest_lag",
    "items_held",
];

const WORDS: &[&str] = &[
    "the",
    "journal",
    "store",
    "batch",
    "commits",
    "before",
    "fan-out",
    "so",
    "a",
    "subscriber",
    "never",
    "sees",
    "revision",
    "lacks",
    "cursor",
    "advances",
    "past",
    "boundary",
    "written",
    "once",
    "replica",
    "catches",
    "up",
    "from",
    "its",
    "tail",
    "and",
    "then",
    "pages",
    "older",
    "rows",
    "when",
    "reader",
    "scrolls",
    "turn",
    "folds",
    "to",
    "opener",
    "answer",
    "while",
    "running",
    "travels",
    "as",
    "items",
    "outline",
    "entry",
    "budget",
    "trims",
    "old",
    "turns",
    "copy",
    "keeps",
    "whole",
    "owner",
    "opens",
    "check",
    "test",
    "passes",
    "fails",
    "because",
    "lock",
    "holds",
    "for",
    "at",
    "most",
    "six",
    "milliseconds",
    "cost",
    "per",
    "frame",
    "which",
    "is",
    "what",
    "number",
    "comes",
    "change",
    "lands",
    "with",
    "evidence",
    "message",
    "reads",
    "link",
    "closes",
    "retry",
    "timestamps",
    "say",
    "whether",
    "close",
    "preceded",
    "client",
    "draws",
    "given",
    "view",
    "decides",
    "every",
    "row",
];

const COMMANDS: &[&str] = &[
    "cargo nextest run -p {crate}",
    "cargo check -p {crate}",
    "just lint",
    "git diff --stat",
    "rg -n 'catch_up' crates/{crate}",
    "just test-crate {crate}",
    "cargo clippy -p {crate} --all-targets",
];

const DESCRIPTIONS: &[&str] = &[
    "Run the crate's tests",
    "Check the crate compiles",
    "Run the quick checks",
    "See what changed",
    "Find where catch-up is decided",
    "Run the lints on the crate",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_is_the_same_every_time_and_a_shorter_one_is_its_prefix() {
        assert_eq!(long(), long());
        assert_eq!(short().turns, long().turns[..SHORT_TURNS]);
        assert_eq!(
            catch_up().turns,
            generate("all", SEED, LONG_TURNS + CATCH_UP_TURNS).turns[LONG_TURNS..]
        );
    }

    #[test]
    fn the_long_chat_has_the_shape_the_benchmarks_promise() {
        let chat = long();
        assert_eq!(chat.turns.len(), LONG_TURNS);
        for turn in &chat.turns {
            assert!(
                (30..=80).contains(&turn.tool_calls()),
                "{}",
                turn.tool_calls()
            );
        }
        let ends =
            |want: fn(&End) -> bool| chat.turns.iter().filter(|turn| want(&turn.end)).count();
        assert_eq!(ends(|end| matches!(end, End::Failed { .. })), 1);
        assert_eq!(ends(|end| matches!(end, End::Stopped)), 1);
        let steered = chat
            .turns
            .iter()
            .filter(|turn| {
                turn.items
                    .iter()
                    .any(|item| matches!(item, Item::Steer { .. }))
            })
            .count();
        assert!(steered >= 3, "{steered} steered turns");
        for turn in chat.turns.iter().filter(|turn| turn.end == End::Done) {
            let Some(Item::Text { chunks }) = turn.items.last() else {
                panic!("a done turn ends in its answer");
            };
            let answer: usize = chunks.iter().map(String::len).sum();
            assert!((500..=4_200).contains(&answer), "{answer}");
            assert!(chunks.concat().ends_with(&turn.mark));
        }
        // Thousands of items, megabytes of them, as a long real chat holds.
        assert!(chat.items() > 5_000, "{}", chat.items());
        assert!(chat.bytes() > 5_000_000, "{}", chat.bytes());
    }

    #[test]
    fn every_turn_ends_in_its_steps_and_the_chat_round_trips_as_json() {
        let chat = long();
        let steps = chat.steps("long");
        let ends = steps
            .iter()
            .filter(|step| matches!(step, Step::TurnEnd | Step::AuthFailed { .. }))
            .count();
        assert_eq!(ends, LONG_TURNS);
        let text = serde_json::to_string(&chat).unwrap();
        assert_eq!(serde_json::from_str::<Chat>(&text).unwrap(), chat);
    }

    #[test]
    fn the_stream_runs_its_seconds_at_its_rate() {
        let turn = stream();
        let paused: u64 = turn
            .items
            .iter()
            .map(|item| match item {
                Item::Pause { ms } => *ms,
                _ => 0,
            })
            .sum();
        let steady = STREAM_SECONDS - STREAM_SECONDS / STREAM_BURST_EVERY;
        assert_eq!(paused, (steady * 1_000) as u64);
        let shown = turn.items_shown() - 1;
        assert!(
            shown >= steady * STREAM_ITEMS_PER_SECOND + 6 * STREAM_BURST,
            "{shown}"
        );
    }
}
