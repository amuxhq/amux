//! Markdown parsed by the shared parser for clients that draw without the
//! bridge: the iPhone catalogue, the Android storybook and the client tests
//! that draw prose. Each builds its rows from values
//! alone, and a row's words come parsed, so the parse they would have had
//! is checked in here: `cargo run -p ios-tools -- markdown-fixtures` writes
//! it and `--check` fails when the committed file differs.
//!
//! A client looks a text up by its source, so a story keeps its words
//! where it uses them. A text a story uses must be listed here, word for
//! word; the lookup fails loudly for one that is not.

use std::path::PathBuf;

use serde::Serialize;
use ui_format::{InlineRun, Markdown, inline_runs};

fn repository() -> PathBuf {
    source_tree::crate_dir!()
        .parent()
        .and_then(|p| p.parent())
        .expect("ios-tools lives under crates/")
        .to_path_buf()
}

fn write_or_check(
    command: &str,
    files: &[(&str, String)],
    check: bool,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = repository();
    for (relative, generated) in files {
        let path = root.join(relative);
        if check {
            let committed = std::fs::read_to_string(&path).unwrap_or_default();
            if committed != *generated {
                return Err(format!(
                    "{relative} is out of date; run `cargo run -p ios-tools -- {command}`"
                )
                .into());
            }
        } else {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, generated)?;
        }
    }
    Ok(())
}

/// Where the fixtures live, from the repository root. The Swift package
/// bundles the file as a resource and the Android storybook reads it from
/// the same place, so every client draws the same parse.
pub const OUTPUT: &str = "apps/apple/Packages/AmuxCore/Tests/Fixtures/markdown-fixtures.json";

/// Every text the stories, the catalogue and the client tests draw as prose.
const SOURCES: &[&str] = &[
    // The iPhone catalogue and the Android storybook.
    "Collapse the pairing errors onto one string.",
    "Here is the screen and the log.",
    "These two, then run the suite.",
    "Use the new error table instead.",
    "> The retry only fires when the socket closes cleanly.\n\nOh **really**?",
    "Why does this fail?",
    "The view acknowledges a frame before it has drawn it, so one more arrives than it has lines.",
    "3 specs updated, all green.",
    "Please rebase onto main first.",
    "Done. The three arms are one now.",
    "Plan how to collapse the pairing errors.",
    "Done. The three arms are one now, and the new test asserts on the single string. Clippy still flags an unused import I left for you to decide on.",
    "Drop the unused import and run the whole suite.",
    "Split the pairing audit four ways and report back.",
    "Survey the relay\u{2019}s retry path: where a dropped link is retried, and what bounds it.",
    "The dialler retries a dropped link with backoff capped at 30 s, and gives up after the link\u{2019}s deadline. The cap is `MAX_BACKOFF` in dial.rs.",
    "Done. The three arms are **one** now:\n\n- `Code::NotFound` and `Code::InvalidPin` share one string\n- the new test asserts on it\n\n```rust\n_ => \"could not pair, check the code\",\n```",
    "The guard now names the host:\n\n```swift\n// Refuse a pairing the host did not offer.\nfunc refuse(_ code: Int) throws -> String {\n    guard code > 0 else { throw PairingError.unknown }\n    return \"no such host: \\(code)\"\n}\n```\n\n```ts\nexport const retry = (tries: number): Promise<void> => wait(250 * tries)\n```\n\n```diff\n-      Code::NotFound => \"no such host\",\n+      _ => \"could not pair, check the code\",\n```",
    "The client maps gRPC statuses onto distinct strings in three places. The protocol refuses to distinguish them, so the client must not either.\n\n1. One arm, one string\n2. Update the three specs",
    // The client tests that draw prose.
    "1. Split the read path.\n2. Run the spec suite.",
    "1. Split read and write paths.\n2. Add unit tests.",
    "1. Split read and write paths.",
    "Updated backoff logic in `retry.rs`.",
    "```rust\r\nfn a() {}\r\nfn b() {}\r\n```\r\n",
    // The Android tests.
    "# Release Plan\n## Verification Steps\nCheck **bold**, *italic*, ~~old~~, and `cargo test` inline.\n\n- First bullet\n  - Nested bullet\n1. Step one\n2. Step two\n\n---",
    "```rust\nfn main() {\n    println!(\"hello\");\n}\n```",
    "```diff\n@@ -1,2 +1,2 @@\n-old line\n+new line\n context line\n```",
    "> Keep surfaces neutral.\n> Spend colour only on attention.\n\n| Crate | Role |\n| --- | --- |\n| app-bridge | Shared runtime |\n| app-jni | Android JNI |",
    "See [amux docs](https://amux.sh/docs) and [ignored](amux://callback).",
    "First part.\n\nSecond part.",
    "9. Nine\n10. Ten",
    "- [x] Write the parser\n- [ ] Port the clients",
];

/// Texts drawn while they are still being written.
const STREAMING: &[&str] = &[
    "Checking which crates read the table first.",
    "Here is the loop:\n\n```python\nfor host in hosts:\n    if host.reachable:\n        pair(host, retries=3",
];

/// Labels an agent wrote, such as questions and options, whose inline
/// markdown the stories draw. A label with no markup in it needs no entry:
/// it is its words.
const LABELS: &[&str] = &[
    "`q1/README.md` is absent; `../plan1/README.md` has two lines (`UPDATED`, `done`). Which should be used?",
    "`q1/README.md` is absent; `../plan1/README.md` has two lines. Which should be used?",
    "Create `README.md`",
    "Create the missing file with exactly one line: `UPDATED`.",
    "Change `../plan1/README.md` instead.",
];

#[derive(Serialize)]
struct Fixtures {
    /// Finished texts, parsed.
    finished: Vec<Markdown>,
    /// Texts still being written, parsed as such.
    streaming: Vec<Markdown>,
    /// Labels, read for their inline markdown.
    labels: Vec<Label>,
    /// The markdown gallery, in order.
    gallery: Vec<Shown>,
}

#[derive(Serialize)]
struct Shown {
    name: String,
    markdown: Markdown,
}

#[derive(Serialize)]
struct Label {
    source: String,
    runs: Vec<InlineRun>,
}

/// The fixtures file's contents.
pub fn generate() -> String {
    let fixtures = Fixtures {
        finished: SOURCES
            .iter()
            .map(|source| Markdown::parse(source, false))
            .collect(),
        streaming: STREAMING
            .iter()
            .map(|source| Markdown::parse(source, true))
            .collect(),
        labels: LABELS
            .iter()
            .map(|source| Label {
                source: (*source).to_owned(),
                runs: inline_runs(source),
            })
            .collect(),
        gallery: ui_format::gallery()
            .into_iter()
            .map(|(name, markdown)| Shown {
                name: name.to_owned(),
                markdown,
            })
            .collect(),
    };
    let mut json = serde_json::to_string_pretty(&fixtures).expect("fixtures serialize");
    json.push('\n');
    json
}

/// `markdown-fixtures [--check]`, run from anywhere in the repository.
pub fn main(args: &[String]) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let check = match args {
        [] => false,
        [flag] if flag == "--check" => true,
        _ => return Err("usage: ios-tools markdown-fixtures [--check]".into()),
    };
    write_or_check("markdown-fixtures", &[(OUTPUT, generate())], check)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn the_committed_fixtures_match_the_parser() {
        let committed = std::fs::read_to_string(repository().join(OUTPUT)).unwrap_or_default();
        assert!(
            committed == generate(),
            "run `cargo run -p ios-tools -- markdown-fixtures` and commit the result"
        );
    }

    #[test]
    fn each_text_is_listed_once() {
        let mut seen = HashSet::new();
        for source in SOURCES.iter().chain(STREAMING).chain(LABELS) {
            assert!(seen.insert(source), "listed twice: {source:?}");
        }
    }
}
