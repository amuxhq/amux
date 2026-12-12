//! Code coloured for an app to draw. These stand with the values rather
//! than the runtime's calls because colouring needs no runtime: an app's
//! screens drawn from values alone, such as the Mac's storybook, colour
//! their code as the app does.

use ui_code::Highlighter;
use ui_view::{HighlightedCode, PatchHunk};

#[uniffi::export]
pub fn highlight_block(code: String, info: String, streaming: bool) -> HighlightedCode {
    ui_code::highlight_block(Highlighter::shared(), &code, &info, streaming)
}

#[uniffi::export]
pub fn highlight_patch(path: String, hunks: Vec<PatchHunk>) -> HighlightedCode {
    ui_code::highlight_patch(Highlighter::shared(), &path, &hunks)
}

#[uniffi::export]
pub fn highlight_file(path: String, text: String) -> HighlightedCode {
    ui_code::highlight_file(Highlighter::shared(), &path, &text)
}

#[cfg(test)]
mod tests {
    use ui_code::Language;
    use ui_view::{HunkStart, LineKind, PatchLine};

    use super::*;

    #[test]
    #[cfg_attr(
        miri,
        ignore = "colours through tree-sitter's grammars, which are C code Miri cannot run"
    )]
    fn code_is_coloured_by_the_shared_view() {
        // Grammars build in the background on first use; built here, every
        // answer is settled and coloured.
        for language in [Language::Rust, Language::Python] {
            Highlighter::shared().prepare(language);
        }
        let block = highlight_block(
            "fn main() {}\n// done\n".into(),
            "rust title=main.rs".into(),
            false,
        );
        assert!(block.settled);
        assert_eq!(block.lines.len(), 2);
        assert_eq!(block.hashes.len(), 2);
        // Line 0 starts with `fn` (bytes 0..2, Keyword tag 1); line 1 is `// done` (bytes 0..7, Comment tag 6).
        assert_eq!(&block.lines[0][0..3], &[0, 2, 1]);
        assert_eq!(block.lines[1], vec![0, 7, 6]);

        // No language is plain, and settled: nothing will colour it.
        let plain = highlight_block("fn main() {}\n// done\n".into(), String::new(), true);
        assert!(plain.settled);
        assert!(plain.lines[0].is_empty());

        let hunks = vec![
            PatchHunk {
                start: Some(HunkStart { old: 3, new: 3 }),
                lines: vec![
                    PatchLine {
                        number: Some(3),
                        kind: LineKind::Removed,
                        text: "    s = \"\"\"".into(),
                    },
                    PatchLine {
                        number: Some(3),
                        kind: LineKind::Added,
                        text: "    n = 1".into(),
                    },
                    PatchLine {
                        number: Some(4),
                        kind: LineKind::Added,
                        text: "    t = \"\"\"".into(),
                    },
                ],
            },
            PatchHunk {
                start: Some(HunkStart { old: 40, new: 40 }),
                lines: vec![PatchLine {
                    number: Some(40),
                    kind: LineKind::Added,
                    text: "    m = 2".into(),
                }],
            },
        ];
        let patch = highlight_patch("src/pair.py".into(), hunks);
        assert!(patch.settled);
        assert_eq!(
            patch.lines.len(),
            4,
            "a line for each of the hunks' lines, hunk after hunk"
        );
        let has = |line: usize, start: u32, end: u32, tag: u32| {
            patch.lines[line]
                .as_chunks::<3>()
                .0
                .contains(&[start, end, tag])
        };
        // The added line is read as the new file reads, outside the string the
        // removed line opened (`1` at bytes 8..9, Number tag 3).
        assert!(has(1, 8, 9, 3), "{patch:?}");
        // The string the first hunk leaves open does not reach the second,
        // which is elsewhere in the file (`2` at bytes 8..9, Number tag 3).
        assert!(has(3, 8, 9, 3), "{patch:?}");
    }
}
