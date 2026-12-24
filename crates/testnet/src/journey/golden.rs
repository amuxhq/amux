//! How a phone's screen is recorded and compared, the same for the iPhone
//! and the Android app: one line per element a screen reader finds, in the
//! order it reads them, saying what it is, what it is called and what else is
//! said of it, held against the reviewed
//! `journeys/goldens/<client>/<story>/<label>.said.txt`. Where anything is
//! drawn is the pages' own tests' to check; what moves with the run (an age,
//! a key, a duration) is masked.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::line_diff;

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
/// The app's version and build, new with every release.
static VERSION: LazyLock<Regex> = LazyLock::new(|| regex(r"\b\d+\.\d+\.\d+ \(\d+\)"));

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

    /// Where a screen's photograph goes, beside what it said: for a person
    /// to look at, never compared, since a display depends on the machine
    /// drawing it.
    pub(crate) fn picture(&self, label: &str) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.drawn).map_err(|error| error.to_string())?;
        Ok(self.drawn.join(format!("{label}.png")))
    }

    /// Holds what was drawn as `label` against its golden. With updating on,
    /// one that differs is rewritten instead, and said; one that matches is
    /// left alone.
    pub(crate) fn compare(&self, label: &str, drawn: &str) -> Result<Option<String>, String> {
        let name = format!("{label}.said.txt");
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
            if approved == drawn {
                return Ok(None);
            }
            format!(
                "the screen says something else: {}\n{}",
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

/// What a screen reader says of a screen, a line to an element.
pub(crate) fn screen(elements: &[Value]) -> String {
    elements
        .iter()
        .map(|element| line(element) + "\n")
        .collect()
}

fn line(element: &Value) -> String {
    let said = |key: &str| element[key].as_str().filter(|said| !said.is_empty());
    let mut line = format!(
        "{} {}",
        said("role").unwrap_or("text"),
        said("name").unwrap_or_default()
    );
    if let Some(value) = said("value") {
        line += &format!(" | {value}");
    }
    let folds = element["open"].as_bool();
    for (so, word) in [
        (element["enabled"] == false, "off"),
        (element["selected"] == true, "selected"),
        (folds == Some(true), "open"),
        (folds == Some(false), "folded"),
    ] {
        if so {
            line += &format!(" ({word})");
        }
    }
    normalize(&line.replace('\n', "\\n"))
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
    let text = VERSION.replace_all(&text, "<version>");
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_screen_is_recorded_as_it_is_said() {
        let elements = [
            json!({"role": "heading", "name": "Agents"}),
            json!({"role": "button", "name": "work, Working, 34s ago", "enabled": true}),
            json!({"role": "button", "name": "Send", "value": "Nothing is written", "enabled": false}),
            json!({"role": "button", "name": "Worked for 1m 4s", "open": false}),
            json!({"role": "text", "name": "one\ntwo", "selected": true}),
        ];
        assert_eq!(
            screen(&elements).lines().collect::<Vec<_>>(),
            [
                "heading Agents",
                "button work, Working, <age>",
                "button Send | Nothing is written (off)",
                "button Worked for <t> (folded)",
                "text one\\ntwo (selected)",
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
            normalize(&format!("Fingerprint, {whole}")),
            "Fingerprint, <key>"
        );
        assert_eq!(
            normalize("Identity, amux-iphone-1 · 9ab9…c45d"),
            "Identity, <device> · <key>"
        );
        assert_eq!(normalize("Number, 9 7 0 0 4 4"), "Number, <number>");
        assert_eq!(
            normalize("/tmp/amux-phone-journey/net"),
            "/tmp/amux-phone-journey/net"
        );
    }

    #[test]
    fn durations_countdowns_and_versions_are_masked() {
        assert_eq!(normalize("Worked 1ms · $0.00"), "Worked <t> · $0.00");
        assert_eq!(
            normalize("expires in 4m. 1m 4s, 1.2s"),
            "expires in <t>. <t>, <t>"
        );
        assert_eq!(normalize("5 minutes of work"), "5 minutes of work");
        assert_eq!(normalize("resets 9:41 PM"), "resets <time>");
        assert_eq!(normalize("amux 1.0.54 (64)"), "amux <version>");
    }
}
