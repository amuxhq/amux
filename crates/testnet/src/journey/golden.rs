//! How a phone's screen is recorded and compared, the same for the iPhone
//! and the Android app: one line per element the app's door reports, its
//! name, its words and where it is drawn, held against the reviewed
//! `journeys/goldens/<client>/<story>/<label>.elements.txt`.
//!
//! What moves with the run (an age, a key, an id) is masked. The chat's
//! header and composer are drawn around every screen of a chat, so there
//! they are recorded only as being there and in what state; their words and
//! places are recorded by [`bars`], on the few screens taken of them. A
//! changed word in the composer then moves those screens and no others, and
//! what else moved in a recording stays readable.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use net_harness::door::Readiness;
use regex::Regex;
use serde_json::Value;

use super::line_diff;

/// A surface a view reports under a name ending here holds text that moves
/// with the run (an age, a scratch path); its words are left out.
const VOLATILE: &str = ".volatile";
/// This phone's own name, key and build, which change with the device a run
/// is given, every fresh install and every release.
const OWN_IDENTITY: [&str; 3] = ["you.name", "you.fingerprint", "you.version"];
/// The chat's header and composer: the containers and what stands in them.
const BARS: [&str; 12] = [
    "chat.topBar",
    "chat.header",
    "chat.title",
    "chat.more",
    "chat.composer",
    "chat.field",
    "chat.attach",
    "chat.model",
    "chat.dictate",
    "chat.send",
    "chat.stop",
    "chat.resume",
];
/// How far a line with masked words may move sideways or change width:
/// "Worked 9s" is narrower than "Worked 12s", and trailing text moves its
/// left edge.
const MASKED_SLACK: i64 = 16;

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

/// Relative ages move with the clock.
static AGE: LazyLock<Regex> = LazyLock::new(|| regex(r"\b(just now|\d+[smhd] ago)\b"));
/// A key made fresh with every install: whole, as sixteen groups of four
/// hex digits, or shortened to its ends.
static KEY: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\b[0-9a-f]{4}(?: [0-9a-f]{4}){15}\b|\b[0-9a-f]{4}…[0-9a-f]{4}\b"));
/// The leased device's name, which the phone shows as its own: which of the
/// pool's devices a run is given is not the run's to choose.
static DEVICE: LazyLock<Regex> = LazyLock::new(|| regex(r"\bamux-[a-z]+-\d+\b"));
/// The number two pairing devices compare, as it is shown and as a screen
/// reader says it, digit by digit: new with every pairing.
static NUMBER: LazyLock<Regex> = LazyLock::new(|| regex(r"\b(Number\W+)\d(?: ?\d){5}\b"));
/// Durations measured on the run's own clock, and countdowns.
static DURATION: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\b\d+m \d+s\b|\b\d+(?:\.\d+)?(?:ms|s|m|h)\b"));
/// When a usage limit resets: a time of day on the run's wall clock, or a
/// weekday.
static RESETS: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\bresets (?:\d{1,2}:\d{2}(?:\s?[AP]M)?|[A-Z][a-z]{2})"));
static UUID: LazyLock<Regex> =
    LazyLock::new(|| regex(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}"));
static PROMPT: LazyLock<Regex> = LazyLock::new(|| regex(r"\bprompt:[0-9a-f]{32}\b"));
/// A scripted provider's row ids: a part made for the run, then the row's
/// own number, which is kept.
static FAKE_ROW: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\b(toolu_fake|msg_fake|msg_|exec-|call_)[0-9a-f]{8}([0-9a-f]{16})\b"));
/// Masked words, whose drawn width still follows what they said.
static MASKED: LazyLock<Regex> = LazyLock::new(|| regex(r"<(?:age|key|device|number|t|time)>"));

/// Where a run's screens are held: what it drew, and the reviewed record it
/// is compared with.
pub(crate) struct Goldens {
    drawn: PathBuf,
    /// None when the run's screens are only looked at.
    approved: Option<PathBuf>,
    update: bool,
}

impl Goldens {
    pub(crate) fn new(output: &Path, approved: Option<PathBuf>) -> Goldens {
        Goldens {
            drawn: output.join("actual"),
            approved,
            update: std::env::var("UPDATE_JOURNEY_GOLDENS").is_ok_and(|value| value == "1"),
        }
    }

    /// Where a screen's photograph goes, beside its elements: for a person
    /// to look at, never compared, since a display depends on the machine
    /// drawing it.
    pub(crate) fn picture(&self, label: &str) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.drawn).map_err(|error| error.to_string())?;
        Ok(self.drawn.join(format!("{label}.png")))
    }

    /// Holds what was drawn as `label` against its golden. With updating on,
    /// one that differs is rewritten instead, and said; one that matches is
    /// left alone, so a near match never churns.
    pub(crate) fn compare(&self, label: &str, drawn: &str) -> Result<Option<String>, String> {
        let name = format!("{label}.elements.txt");
        std::fs::create_dir_all(&self.drawn).map_err(|error| error.to_string())?;
        std::fs::write(self.drawn.join(&name), drawn).map_err(|error| error.to_string())?;
        let Some(approved) = &self.approved else {
            return Ok(None);
        };
        if self.update && std::env::var_os("CI").is_some() {
            return Err("rewriting goldens is refused in CI".to_owned());
        }
        let path = approved.join(name);
        let differs = if path.exists() {
            let approved = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
            if same(&approved, drawn) {
                return Ok(None);
            }
            format!(
                "geometry differs: {}\n{}",
                path.display(),
                line_diff(&approved, drawn)
            )
        } else {
            format!("missing golden {}; review a rewritten one", path.display())
        };
        if !self.update {
            return Err(differs);
        }
        std::fs::create_dir_all(approved).map_err(|error| error.to_string())?;
        std::fs::write(&path, drawn).map_err(|error| error.to_string())?;
        Ok(Some(format!(
            "rewrote {label}: {}",
            differs.lines().next().unwrap_or_default()
        )))
    }
}

/// The ids the net made this run, by the names its topology declared.
pub(crate) fn names(ready: &Readiness) -> BTreeMap<String, String> {
    let hosts = ready
        .hosts
        .iter()
        .map(|host| (host.host_id.to_string(), host.name.clone()));
    let agents = ready
        .agents
        .iter()
        .map(|agent| (agent.id.to_string(), agent.name.clone()));
    hosts.chain(agents).collect()
}

/// A screen: every element's line, the elements named in `volatile` without
/// their words, and the chat's bars as being there and in what state.
pub(crate) fn screen(
    elements: &[Value],
    volatile: &[&str],
    ids: &BTreeMap<String, String>,
) -> String {
    let bars = bar_frames(elements);
    lines(elements, ids, |element| {
        let name = identifier(element);
        if BARS.contains(&name) {
            return Some(format!(
                "{name} | <bar> | {}{}",
                normalize(&words(element, "value")),
                state(element)
            ));
        }
        if name.is_empty() && within(element, &bars) {
            return None;
        }
        if name.ends_with(VOLATILE) || volatile.contains(&name) || OWN_IDENTITY.contains(&name) {
            // Its size follows its words (a duration's width), so only that
            // it is drawn is recorded.
            return Some(format!("{name} | <volatile>"));
        }
        Some(whole(element))
    })
}

/// The chat's bars alone, whole: their words, what VoiceOver reads of them
/// and where they stand.
pub(crate) fn bars(elements: &[Value], ids: &BTreeMap<String, String>) -> String {
    let bars = bar_frames(elements);
    lines(elements, ids, |element| {
        let name = identifier(element);
        (BARS.contains(&name) || (name.is_empty() && within(element, &bars)))
            .then(|| whole(element))
    })
}

fn lines(
    elements: &[Value],
    ids: &BTreeMap<String, String>,
    line: impl Fn(&Value) -> Option<String>,
) -> String {
    elements
        .iter()
        .filter_map(line)
        .map(|line| named_ids(&line, ids) + "\n")
        .collect()
}

/// An element's name, its words and where it is drawn, in whole points.
fn whole(element: &Value) -> String {
    let place: Vec<String> = frame(element)
        .iter()
        .map(|side| (side.round_ties_even() as i64).to_string())
        .collect();
    format!(
        "{} | {} | {}{}",
        identifier(element),
        normalize(&format!(
            "{} | {}",
            words(element, "label"),
            words(element, "value")
        )),
        place.join(","),
        state(element)
    )
}

pub(crate) fn identifier(element: &Value) -> &str {
    element["identifier"].as_str().unwrap_or_default()
}

/// Whether an element can be acted on: a missing `enabled` means it can,
/// and a null one that it cannot.
pub(crate) fn enabled(element: &Value) -> bool {
    match element.get("enabled") {
        None => true,
        Some(Value::Null) => false,
        Some(value) => value.as_bool().unwrap_or(true),
    }
}

fn state(element: &Value) -> &'static str {
    if enabled(element) { "" } else { " (disabled)" }
}

/// An element's `key` on one line, as its record is.
fn words(element: &Value, key: &str) -> String {
    element[key]
        .as_str()
        .unwrap_or_default()
        .replace('\n', "\\n")
}

fn frame(element: &Value) -> [f64; 4] {
    ["x", "y", "width", "height"].map(|side| element["frame"][side].as_f64().unwrap_or_default())
}

fn bar_frames(elements: &[Value]) -> Vec<[f64; 4]> {
    elements
        .iter()
        .filter(|element| BARS.contains(&identifier(element)))
        .map(frame)
        .collect()
}

/// Whether an element stands inside one of `bars`, to the rounding of a
/// point.
fn within(element: &Value, bars: &[[f64; 4]]) -> bool {
    let [x, y, width, height] = frame(element);
    bars.iter().any(|bar| {
        x >= bar[0] - 1.0
            && y >= bar[1] - 1.0
            && x + width <= bar[0] + bar[2] + 1.0
            && y + height <= bar[1] + bar[3] + 1.0
    })
}

/// Every id the net made this run, as the name it was declared by; any
/// other id as `<id>`.
fn named_ids(text: &str, ids: &BTreeMap<String, String>) -> String {
    let text = UUID.replace_all(text, |found: &regex::Captures| {
        format!("<{}>", ids.get(&found[0]).map_or("id", String::as_str))
    });
    let text = PROMPT.replace_all(&text, "prompt:<id>");
    FAKE_ROW.replace_all(&text, "${1}<run>${2}").into_owned()
}

/// Ages, keys, the phone's own name, durations, reset times and the served
/// net's scratch suffixes, masked as the terminal driver masks ages and
/// scratch paths.
fn normalize(text: &str) -> String {
    let text = AGE.replace_all(text, "<age>");
    let text = KEY.replace_all(&text, "<key>");
    let text = DEVICE.replace_all(&text, "<device>");
    let text = NUMBER.replace_all(&text, "${1}<number>");
    let text = DURATION.replace_all(&text, "<t>");
    let text = RESETS.replace_all(&text, "resets <time>");
    mask_scratch(&text)
}

/// The served net's scratch suffixes (`aj-` or `testnet` and up to eight
/// word characters ending a word) as `x`s, keeping every width.
fn mask_scratch(text: &str) -> String {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let head = ["aj-", "testnet"]
            .into_iter()
            .find(|head| rest.starts_with(head));
        if let Some(head) = head {
            let tail = &rest[head.len()..];
            let run = tail.len() - tail.trim_start_matches(word).len();
            if (1..=8).contains(&run) {
                out.push_str(head);
                out.push_str(&"x".repeat(run));
                at += head.len() + run;
                continue;
            }
        }
        let next = rest.chars().next().expect("not at the end");
        out.push(next);
        at += next.len_utf8();
    }
    out
}

/// Whether two records hold the same lines, in any order.
///
/// Each line carries its own frame, so the order says nothing about where
/// anything is drawn; it is the order the app reduced the screen's reports
/// in and the system walked its accessibility tree, and both move between
/// runs of one build. An exact line is matched before a near one, so a near
/// match never takes the line another needed exactly.
fn same(approved: &str, drawn: &str) -> bool {
    let mut left: Vec<&str> = drawn.lines().collect();
    let mut near = Vec::new();
    for line in approved.lines() {
        match left.iter().position(|candidate| *candidate == line) {
            Some(at) => {
                left.remove(at);
            }
            None => near.push(line),
        }
    }
    for line in near {
        match left.iter().position(|candidate| same_line(line, candidate)) {
            Some(at) => {
                left.remove(at);
            }
            None => return false,
        }
    }
    left.is_empty()
}

fn same_line(approved: &str, drawn: &str) -> bool {
    if approved == drawn {
        return true;
    }
    if !MASKED.is_match(approved) {
        return false;
    }
    let parts = |line: &str| -> Option<(String, String, Vec<i64>)> {
        let (words, place) = line.rsplit_once(" | ").unwrap_or(("", line));
        let (frame, state) = place.split_once(' ').unwrap_or((place, ""));
        let numbers: Vec<i64> = frame
            .split(',')
            .map(|value| value.parse().ok())
            .collect::<Option<_>>()?;
        (numbers.len() == 4).then(|| (words.to_owned(), state.to_owned(), numbers))
    };
    let (Some((words, state, frame)), Some((drawn_words, drawn_state, drawn_frame))) =
        (parts(approved), parts(drawn))
    else {
        return false;
    };
    (words, state) == (drawn_words, drawn_state)
        && (frame[1], frame[3]) == (drawn_frame[1], drawn_frame[3])
        && (frame[0] - drawn_frame[0]).abs() <= MASKED_SLACK
        && (frame[2] - drawn_frame[2]).abs() <= MASKED_SLACK
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::phone::tests::element;
    use super::*;

    const AGENT: &str = "082210b9-b56d-4557-b77b-5303f1eca198";

    /// A chat with its header and composer, as the iPhone's door reports
    /// one: what the app declares by name, then what VoiceOver reaches.
    fn chat(model: &str) -> Vec<Value> {
        let mut header = element("chat.header", [76.0, 66.0, 118.0, 36.0], Some("work"));
        header["value"] = json!("live");
        let mut send = element("chat.send", [335.0, 779.0, 44.0, 44.0], Some("Send"));
        send["enabled"] = json!(false);
        vec![
            element("chat.row.prose", [16.0, 236.0, 370.0, 33.0], Some("Done.")),
            header,
            element("chat.model", [72.0, 779.0, 192.0, 44.0], Some(model)),
            send,
            element("", [16.0, 236.0, 370.0, 33.0], Some("Done.")),
            element("", [72.4, 778.6, 192.0, 44.0], Some(model)),
        ]
    }

    #[test]
    fn a_screen_says_the_chats_bars_are_there_and_in_what_state() {
        let drawn = screen(&chat("claude · Medium"), &[], &BTreeMap::new());
        assert_eq!(
            drawn.lines().collect::<Vec<_>>(),
            [
                "chat.row.prose | Done. |  | 16,236,370,33",
                "chat.header | <bar> | live",
                "chat.model | <bar> | ",
                "chat.send | <bar> |  (disabled)",
                " | Done. |  | 16,236,370,33",
            ]
        );
        assert_eq!(drawn, screen(&chat("claude · High"), &[], &BTreeMap::new()));
    }

    #[test]
    fn the_bars_alone_are_recorded_whole() {
        let drawn = bars(&chat("claude · Medium"), &BTreeMap::new());
        assert_eq!(
            drawn.lines().collect::<Vec<_>>(),
            [
                "chat.header | work | live | 76,66,118,36",
                "chat.model | claude · Medium |  | 72,779,192,44",
                "chat.send | Send |  | 335,779,44,44 (disabled)",
                " | claude · Medium |  | 72,779,192,44",
            ]
        );
    }

    #[test]
    fn words_over_several_lines_stay_one_record() {
        let plan = element("chat.row.kind.plan", [0.0; 4], Some("Plan\nStep one"));
        assert_eq!(
            screen(&[plan], &[], &BTreeMap::new()),
            "chat.row.kind.plan | Plan\\nStep one |  | 0,0,0,0\n"
        );
    }

    #[test]
    fn a_screen_names_ids_and_drops_volatile_words() {
        let mut row = element(
            &format!("home.row.{AGENT}"),
            [0.0, 100.4, 390.0, 60.0],
            Some("desk-work, Idle, desk, 34s ago"),
        );
        row["value"] = json!("idle");
        let mut button = element(
            "home.newAgent",
            [350.0, 700.0, 44.0, 44.0],
            Some("New Agent"),
        );
        button["enabled"] = json!(false);
        let elements = [
            row,
            element(
                &format!("home.row.{AGENT}.age.volatile"),
                [340.0, 104.0, 30.0, 14.0],
                None,
            ),
            element(
                "hosts.fact.identity",
                [16.0, 500.0, 358.0, 44.0],
                Some("Identity, amux-iphone-1 · af8c…5013"),
            ),
            button,
            element(
                "home.row.11111111-2222-3333-4444-555555555555",
                [0.0, 0.0, 1.0, 1.0],
                None,
            ),
        ];
        let ids = BTreeMap::from([(AGENT.to_owned(), "desk-work".to_owned())]);
        let drawn = screen(&elements, &["hosts.fact.identity"], &ids);
        assert_eq!(
            drawn.lines().collect::<Vec<_>>(),
            [
                "home.row.<desk-work> | desk-work, Idle, desk, <age> | idle | 0,100,390,60",
                "home.row.<desk-work>.age.volatile | <volatile>",
                "hosts.fact.identity | <volatile>",
                "home.newAgent | New Agent |  | 350,700,44,44 (disabled)",
                "home.row.<id> |  |  | 0,0,1,1",
            ]
        );
    }

    #[test]
    fn scratch_paths_keep_their_width() {
        assert_eq!(
            normalize("/tmp/aj-Ab3dE9_x/testnetC80HLF/desk/work"),
            "/tmp/aj-xxxxxxxx/testnetxxxxxx/desk/work"
        );
    }

    #[test]
    fn keys_numbers_and_the_leased_device_name_are_masked() {
        let whole = ["d326", "50ce", "ef5c", "7836"].repeat(4).join(" ");
        assert_eq!(
            normalize(&format!("Fingerprint | {whole}")),
            "Fingerprint | <key>"
        );
        assert_eq!(
            normalize("Identity, amux-iphone-1 · 9ab9…c45d"),
            "Identity, <device> · <key>"
        );
        assert_eq!(normalize("Name, amux-small-2"), "Name, <device>");
        assert_eq!(normalize("Number | 970044"), "Number | <number>");
        assert_eq!(normalize("Number | 9 7 0 0 4 4"), "Number | <number>");
        assert_eq!(
            normalize("/tmp/amux-phone-journey/net"),
            "/tmp/amux-phone-journey/net"
        );
    }

    #[test]
    fn masked_words_may_change_their_width() {
        let approved = " | Worked <t> |  | 16,271,69,16\nchat.send | Send |  | 335,779,44,44\n";
        assert!(same(approved, &approved.replace("69,16", "71,16")));
        assert!(!same(approved, &approved.replace("16,271", "16,280")));
        assert!(!same(approved, &approved.replace("69,16", "99,16")));
        assert!(!same(approved, &approved.replace("44,44", "46,44")));
        assert!(!same(
            approved,
            &format!("{approved} | Worked <t> |  | 16,271,69,16\n")
        ));
    }

    #[test]
    fn geometry_is_compared_without_its_order() {
        let approved = "home.accounts | Switch account |  | 19,69,30,30\nhome.newAgent | New Agent |  | 338,62,44,44\n";
        let swapped = "home.newAgent | New Agent |  | 338,62,44,44\nhome.accounts | Switch account |  | 19,69,30,30\n";
        let moved = "home.newAgent | New Agent |  | 338,63,44,44\nhome.accounts | Switch account |  | 19,69,30,30\n";
        assert!(same(approved, swapped));
        assert!(!same(approved, moved));
    }

    #[test]
    fn durations_and_countdowns_are_masked() {
        assert_eq!(normalize("Worked 1ms · $0.00"), "Worked <t> · $0.00");
        assert_eq!(
            normalize("expires in 4m. 1m 4s, 1.2s"),
            "expires in <t>. <t>, <t>"
        );
        assert_eq!(normalize("5 minutes of work"), "5 minutes of work");
        assert_eq!(normalize("resets 9:41 PM"), "resets <time>");
    }

    #[test]
    fn a_scripted_row_keeps_its_number_and_loses_its_run() {
        let ids = BTreeMap::new();
        assert_eq!(
            named_ids("chat.row.toolu_fakefe2b46590000000000000003", &ids),
            "chat.row.toolu_fake<run>0000000000000003"
        );
        assert_eq!(
            named_ids("chat.row.msg_faked8a327b90000000000000002:0", &ids),
            "chat.row.msg_fake<run>0000000000000002:0"
        );
        assert_eq!(
            named_ids("chat.row.exec-717f5db50000000000000003", &ids),
            "chat.row.exec-<run>0000000000000003"
        );
        assert_eq!(
            named_ids("chat.row.prompt:9c03555191344a4f9bb93eb812ed5d3c", &ids),
            "chat.row.prompt:<id>"
        );
    }
}
