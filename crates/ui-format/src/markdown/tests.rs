//! The cases every client's own parser handled before this one replaced
//! them, and the choices where they disagreed.

use super::*;

fn blocks(source: &str) -> Vec<ProseBlock> {
    Markdown::parse(source, false).blocks.as_ref().clone()
}

fn streamed(source: &str) -> Vec<ProseBlock> {
    Markdown::parse(source, true).blocks.as_ref().clone()
}

/// Every link in `source` read whole: each run's text with its target.
fn links(source: &str) -> Vec<(String, String)> {
    fn walk(blocks: &[ProseBlock], out: &mut Vec<(String, String)>) {
        for block in blocks {
            match block {
                ProseBlock::Heading { text, .. } | ProseBlock::Paragraph { text } => out.extend(
                    text.iter()
                        .filter_map(|run| Some((run.text.clone(), run.link.clone()?))),
                ),
                ProseBlock::Quote { blocks } => walk(blocks, out),
                ProseBlock::List { items, .. } => {
                    for item in items {
                        walk(&item.blocks, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&blocks(source), &mut out);
    out
}

fn text(runs: &[InlineRun]) -> String {
    runs_text(runs)
}

fn paragraph(block: &ProseBlock) -> &[InlineRun] {
    match block {
        ProseBlock::Paragraph { text } => text,
        other => panic!("expected a paragraph, got {other:?}"),
    }
}

/// Each item's first paragraph's text.
fn item_texts(block: &ProseBlock) -> Vec<String> {
    match block {
        ProseBlock::List { items, .. } => items
            .iter()
            .map(|item| text(paragraph(&item.blocks[0])))
            .collect(),
        other => panic!("expected a list, got {other:?}"),
    }
}

fn open_blocks(source: &str) -> Vec<bool> {
    fn walk(blocks: &[ProseBlock], out: &mut Vec<bool>) {
        for block in blocks {
            match block {
                ProseBlock::Code { closed, .. } => out.push(!closed),
                ProseBlock::Quote { blocks } => walk(blocks, out),
                ProseBlock::List { items, .. } => {
                    for item in items {
                        walk(&item.blocks, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&blocks(source), &mut out);
    out
}

#[test]
fn headings_keep_their_level() {
    let parsed = blocks("## Why it broke");
    assert_eq!(
        parsed,
        vec![ProseBlock::Heading {
            level: 2,
            text: vec![InlineRun::plain("Why it broke")],
        }]
    );
}

#[test]
fn fenced_code_keeps_its_lines_and_its_language() {
    let parsed = blocks("```rust\nlet x = 1;\n    let y = 2;\n```");
    assert_eq!(
        parsed,
        vec![ProseBlock::Code {
            language: "rust".into(),
            code: "let x = 1;\n    let y = 2;".into(),
            closed: true,
        }]
    );
}

#[test]
fn a_fence_with_no_language_says_so_rather_than_guessing() {
    let parsed = blocks("```\nplain\n```");
    assert_eq!(
        parsed,
        vec![ProseBlock::Code {
            language: String::new(),
            code: "plain".into(),
            closed: true,
        }]
    );
}

#[test]
fn a_fence_s_language_is_the_first_word_of_its_info() {
    let ProseBlock::Code { language, .. } =
        &blocks("```rust title=\"main.rs\"\nfn main() {}\n```")[0]
    else {
        panic!("expected code");
    };
    assert_eq!(language, "rust");
}

/// An agent on Windows writes `\r\n`, and an old Mac file a lone `\r`.
/// Both end a line as `\n` does: nothing keeps the `\r`.
#[test]
fn windows_and_old_mac_line_endings_end_a_line() {
    let parsed =
        blocks("## Why\r\n\r\n```rust\r\nlet x = 1;\r\nlet y = 2;\r\n```\r\nDone.\rAgain.");
    assert_eq!(parsed.len(), 3, "{parsed:?}");
    assert_eq!(
        parsed[0],
        ProseBlock::Heading {
            level: 2,
            text: vec![InlineRun::plain("Why")],
        }
    );
    assert_eq!(
        parsed[1],
        ProseBlock::Code {
            language: "rust".into(),
            code: "let x = 1;\nlet y = 2;".into(),
            closed: true,
        }
    );
    assert_eq!(text(paragraph(&parsed[2])), "Done.\nAgain.");
}

#[test]
fn only_a_last_fence_not_closed_yet_is_still_being_written() {
    for (source, open) in [
        ("Here:\n\n```rust\nfn a() {}\nfn b", vec![true]),
        ("```rust\nfn a() {}\n", vec![true]),
        ("```rust\n", vec![true]),
        ("```rust\nfn a() {}\n```", vec![false]),
        ("```rust\nfn a() {}\n```\n\n", vec![false]),
        ("```rust\nfn a() {}\n``", vec![true]),
        ("~~~\nx\n~~~", vec![false]),
        // A shorter fence inside a longer one does not close it.
        ("````md\n```\n", vec![true]),
        ("```a\nx\n```\n\nThen:\n\n```b\ny", vec![false, true]),
        ("- item\n\n  ```sh\n  ls\n  ```", vec![false]),
        ("> ```sh\n> ls\n> ```", vec![false]),
        // A quote's fence the quote has ended is finished.
        ("> ```sh\n> ls\n\nafter", vec![false]),
        // A fence indented four spaces is code, not a closing fence; three
        // spaces still close.
        ("```rust\nfn a() {}\n    ```\n", vec![true]),
        ("```rust\nfn a() {}\n   ```\n", vec![false]),
        // Outside a quote, a line starting `>` is code.
        ("```md\n> ```\n", vec![true]),
        ("```md\n> quoted\n", vec![true]),
        ("```rust\n```", vec![false]),
        ("```rust", vec![true]),
        // A list item's fence a dedented paragraph ends is finished.
        ("- ```sh\n  ls\n\nafter", vec![false]),
        // Indentation alone after the code is not a closing fence, though
        // the parser counts it as the block's.
        ("- ~~~rust\n  fn f() {}\n  ", vec![true]),
        ("- ~~~rust\n  fn f() {}\n  ~~~", vec![false]),
        ("```rust\nfn f() {}\n   ", vec![true]),
    ] {
        assert_eq!(open_blocks(source), open, "{source:?}");
    }
}

/// The empty line after the last newline of a block still being written
/// stays: it says the line before it is complete, which a streaming block
/// colours.
#[test]
fn an_open_block_keeps_its_last_newline() {
    assert_eq!(
        blocks("```rust\nfn a() {}\n"),
        vec![ProseBlock::Code {
            language: "rust".into(),
            code: "fn a() {}\n".into(),
            closed: false,
        }]
    );
}

#[test]
fn lists_keep_their_items_and_their_depth() {
    let parsed = blocks("- one\n- two\n  - nested");
    assert_eq!(parsed.len(), 1);
    let ProseBlock::List {
        ordered,
        depth,
        items,
        ..
    } = &parsed[0]
    else {
        panic!("expected a list");
    };
    assert!(!ordered);
    assert_eq!(*depth, 0);
    assert_eq!(item_texts(&parsed[0]), ["one", "two"]);
    // The nested list is the second item's, a level down.
    let nested = &items[1].blocks[1];
    assert!(
        matches!(nested, ProseBlock::List { depth: 1, .. }),
        "{nested:?}"
    );
    assert_eq!(item_texts(nested), ["nested"]);
}

#[test]
fn a_numbered_list_is_numbered_from_its_first_number() {
    let parsed = blocks("1. first\n2. second");
    assert!(matches!(
        parsed[0],
        ProseBlock::List {
            ordered: true,
            start: 1,
            ..
        }
    ));
    assert_eq!(item_texts(&parsed[0]), ["first", "second"]);

    // CommonMark numbers on from the first: every `1.` still counts up,
    // and a list may start anywhere.
    let parsed = blocks("9. nine\n1. ten");
    assert!(matches!(
        parsed[0],
        ProseBlock::List {
            ordered: true,
            start: 9,
            ..
        }
    ));
    assert_eq!(item_texts(&parsed[0]), ["nine", "ten"]);
}

/// A blank line between items makes a loose list, not two lists, so the
/// numbering carries on.
#[test]
fn items_parted_by_blank_lines_are_one_list() {
    let parsed = blocks("1. first\n\n2. second\n\n3. third");
    assert_eq!(parsed.len(), 1, "{parsed:?}");
    assert_eq!(item_texts(&parsed[0]), ["first", "second", "third"]);
}

#[test]
fn an_item_holds_its_code_and_its_paragraphs() {
    let parsed =
        blocks("1. Run it:\n\n   ```sh\n   cargo test\n   ```\n\n   Then read the output.");
    let ProseBlock::List { items, .. } = &parsed[0] else {
        panic!("expected a list");
    };
    assert_eq!(items.len(), 1);
    assert_eq!(text(paragraph(&items[0].blocks[0])), "Run it:");
    assert_eq!(
        items[0].blocks[1],
        ProseBlock::Code {
            language: "sh".into(),
            code: "cargo test".into(),
            closed: true,
        }
    );
    assert_eq!(
        text(paragraph(&items[0].blocks[2])),
        "Then read the output."
    );
}

#[test]
fn a_task_list_says_which_tasks_are_done() {
    let parsed = blocks("- [x] built\n- [ ] tested\n- plain");
    let ProseBlock::List { items, .. } = &parsed[0] else {
        panic!("expected a list");
    };
    assert_eq!(
        items.iter().map(|item| item.task).collect::<Vec<_>>(),
        [Some(true), Some(false), None]
    );
    assert_eq!(item_texts(&parsed[0]), ["built", "tested", "plain"]);
}

/// A table's second row is its alignment rule, which is punctuation: it
/// gives the columns their alignment and is not a row.
#[test]
fn a_table_s_alignment_rule_is_not_a_row() {
    let parsed = blocks("| Layer | Reads |\n| --- | ---: |\n| claude | yes |\n| codex | no |");
    let ProseBlock::Table {
        alignments,
        header,
        rows,
    } = &parsed[0]
    else {
        panic!("expected a table, got {parsed:?}");
    };
    assert_eq!(alignments, &[TableAlign::None, TableAlign::Right]);
    assert_eq!(
        header.iter().map(|cell| text(cell)).collect::<Vec<_>>(),
        ["Layer", "Reads"]
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].iter().map(|cell| text(cell)).collect::<Vec<_>>(),
        ["claude", "yes"]
    );
    assert_eq!(
        rows[1].iter().map(|cell| text(cell)).collect::<Vec<_>>(),
        ["codex", "no"]
    );
}

#[test]
fn a_table_s_cells_keep_their_inline_style() {
    let parsed = blocks("| Name | Kind |\n|:-|:-:|\n| `ui-view` | **crate** |");
    let ProseBlock::Table {
        alignments, rows, ..
    } = &parsed[0]
    else {
        panic!("expected a table");
    };
    assert_eq!(alignments, &[TableAlign::Left, TableAlign::Center]);
    assert!(rows[0][0][0].code);
    assert!(rows[0][1][0].strong);
}

/// Without the delimiter row under it, a line of pipes is a paragraph:
/// GitHub's rule, where the clients' own parsers took any pipe lines as a
/// table.
#[test]
fn pipes_without_a_delimiter_row_are_a_paragraph() {
    assert_eq!(text(paragraph(&blocks("| one cell")[0])), "| one cell");
    assert_eq!(text(paragraph(&blocks("| a | b |")[0])), "| a | b |");
}

/// While a reply streams, its last line of pipes waits for the row under
/// it, so a table does not first draw as a paragraph of pipes.
#[test]
fn a_streaming_table_header_waits_for_its_delimiter_row() {
    let header = "Here:\n\n| a | b |";
    assert_eq!(
        streamed(header),
        vec![ProseBlock::Paragraph {
            text: vec![InlineRun::plain("Here:")]
        }]
    );
    // Finished, the line is what it is.
    assert_eq!(Markdown::parse(header, false).blocks.len(), 2);
    // Once the delimiter row is there, the table draws, and so do the
    // rows that arrive under it.
    let table = "| a | b |\n|---|---|\n| 1 | 2 |";
    assert!(matches!(
        Markdown::parse(table, true).blocks[0],
        ProseBlock::Table { .. }
    ));
    let ProseBlock::Table { rows, .. } = &Markdown::parse(table, true).blocks[0] else {
        unreachable!();
    };
    assert_eq!(rows.len(), 1);
    // The source a client copies is the whole of it.
    assert_eq!(Markdown::parse(header, true).source, header);
}

/// Cut off after any letter, a reply reads as the start of what it will be:
/// no mark shows that is gone a moment later, and nothing above the line
/// being written changes.
#[test]
fn a_streaming_reply_never_shows_a_mark_that_then_goes() {
    let whole = "Two ways:\n\n1. Read the **outer buoy** now\n2. Run `just test` or \
                 [the docs](docs/README.md)\n3. Ask 2 * 3 times\n\nThen stop.\n- one\n- two";
    let finished = Markdown::parse(whole, false).plain_text();
    let finished: Vec<&str> = finished.lines().collect();
    for end in 1..=whole.len() {
        let so_far = Markdown::parse(&whole[..end], true).plain_text();
        let so_far: Vec<&str> = so_far.lines().collect();
        for (at, line) in so_far.iter().enumerate() {
            let last = at + 1 == so_far.len();
            let right = match last {
                true => finished[at].starts_with(line.trim_end()),
                false => finished[at] == *line,
            };
            assert!(right, "{:?} reads {so_far:?}", &whole[..end]);
        }
    }
    assert!(paragraph(&streamed("It is **bo")[0])[1].strong);
    assert!(paragraph(&streamed("Run `ju")[0])[1].code);
    assert!(paragraph(&streamed("See [**bo")[0])[1].strong);
    assert_eq!(
        text(paragraph(&streamed("Take places[0")[0])),
        "Take places[0"
    );
    // Code is as it stands.
    let code = "```\n**a\n3";
    assert!(matches!(&streamed(code)[0], ProseBlock::Code { code, .. } if code == "**a\n3"));
    // A dash under a paragraph does not make it a heading for a moment.
    assert!(matches!(
        &streamed("Then:\n-")[..],
        [ProseBlock::Paragraph { .. }]
    ));
}

#[test]
fn quotes_keep_their_lines_and_drop_their_marker() {
    let parsed = blocks("> first\n> second");
    let ProseBlock::Quote { blocks } = &parsed[0] else {
        panic!("expected a quote");
    };
    assert_eq!(text(paragraph(&blocks[0])), "first\nsecond");
}

#[test]
fn a_quote_holds_blocks() {
    let parsed = blocks("> ## Note\n>\n> - one\n> - two");
    let ProseBlock::Quote { blocks } = &parsed[0] else {
        panic!("expected a quote");
    };
    assert!(matches!(blocks[0], ProseBlock::Heading { level: 2, .. }));
    assert_eq!(item_texts(&blocks[1]), ["one", "two"]);
}

#[test]
fn lines_with_no_blank_line_between_them_are_one_paragraph() {
    let parsed = blocks("one line\nand its continuation\n\na second paragraph");
    assert_eq!(parsed.len(), 2);
    assert_eq!(
        text(paragraph(&parsed[0])),
        "one line\nand its continuation"
    );
}

/// An agent's single newline is a line break, as Claude's and Codex's own
/// interfaces draw it. A blank line still parts two paragraphs.
#[test]
fn an_agent_s_single_line_breaks_stay_line_breaks() {
    let parsed = blocks("alpha\nbeta\ngamma");
    assert_eq!(parsed.len(), 1);
    assert_eq!(text(paragraph(&parsed[0])), "alpha\nbeta\ngamma");
    assert_eq!(blocks("alpha\n\nbeta").len(), 2);
    // A hard break is one too.
    assert_eq!(text(paragraph(&blocks("alpha  \nbeta")[0])), "alpha\nbeta");
}

/// A file is wrapped at a column for its source, so its single newline is
/// the space CommonMark reads it as; its hard breaks and its paragraphs
/// stay.
#[test]
fn a_soft_break_in_a_file_is_a_space() {
    let file = Markdown::of_file(
        "the daemon runs in the\napp, with one profile\n\nNext.  \nLine.\n\n- an item\n  over two lines",
        "/src/docs/IOS.md",
    );
    assert_eq!(
        text(paragraph(&file.blocks[0])),
        "the daemon runs in the app, with one profile"
    );
    assert_eq!(text(paragraph(&file.blocks[1])), "Next.\nLine.");
    assert_eq!(item_texts(&file.blocks[2]), ["an item over two lines"]);
}

/// A list written without blank lines between its items is tight; one
/// item parted from the next by a blank line makes the whole list loose.
/// A nested list keeps its own reading.
#[test]
fn a_list_says_whether_it_was_written_tight() {
    let tight = |parsed: &ProseBlock| match parsed {
        ProseBlock::List { tight, .. } => *tight,
        other => panic!("expected a list, got {other:?}"),
    };
    assert!(tight(&blocks("- one\n- two")[0]));
    assert!(!tight(&blocks("- one\n\n- two")[0]));
    assert!(!tight(&blocks("- one\n\n  more of one\n- two")[0]));
    let parsed = blocks("- one\n\n- two\n  - nested\n  - again");
    assert!(!tight(&parsed[0]));
    let ProseBlock::List { items, .. } = &parsed[0] else {
        unreachable!()
    };
    assert!(tight(&items[1].blocks[1]));
}

#[test]
fn emphasis_code_spans_and_strikethrough_resolve_rather_than_showing_their_punctuation() {
    let parsed = blocks("run `cargo test` **now** and *soon* ~~not later~~");
    let runs = paragraph(&parsed[0]);
    assert_eq!(text(runs), "run cargo test now and soon not later");
    assert!(runs.iter().any(|run| run.code && run.text == "cargo test"));
    assert!(runs.iter().any(|run| run.strong && run.text == "now"));
    assert!(runs.iter().any(|run| run.emphasis && run.text == "soon"));
    assert!(
        runs.iter()
            .any(|run| run.strikethrough && run.text == "not later")
    );
}

#[test]
fn strong_emphasis_is_both() {
    let parsed = blocks("***both*** and __strong__ and _em_");
    let runs = paragraph(&parsed[0]);
    assert!(
        runs.iter()
            .any(|run| run.strong && run.emphasis && run.text == "both")
    );
    assert!(runs.iter().any(|run| run.strong && run.text == "strong"));
    assert!(runs.iter().any(|run| run.emphasis && run.text == "em"));
}

#[test]
fn snake_case_identifiers_keep_their_underscores() {
    let parsed = blocks("call create_issue and some_var_name");
    let runs = paragraph(&parsed[0]);
    assert_eq!(text(runs), "call create_issue and some_var_name");
    assert!(runs.iter().all(|run| !run.emphasis));
}

#[test]
fn a_sum_keeps_its_stars() {
    for (source, shown) in [
        ("use 1700*1024*1024 bytes", "use 1700*1024*1024 bytes"),
        ("2**10 or 2**20", "2**10 or 2**20"),
        ("`3*4*5` is 3*4*5", "3*4*5 is 3*4*5"),
        ("https://x.dev/1*2*3", "https://x.dev/1*2*3"),
        ("*2*3*", "2*3"),
        ("1700_1024_1024", "1700_1024_1024"),
    ] {
        assert_eq!(text(paragraph(&blocks(source)[0])), shown);
    }
}

#[test]
fn a_link_keeps_its_text_and_its_destination() {
    let parsed = blocks("see [the spec](https://example.com)");
    assert_eq!(
        paragraph(&parsed[0]),
        [
            InlineRun::plain("see "),
            InlineRun {
                text: "the spec".into(),
                link: Some("https://example.com".into()),
                ..InlineRun::default()
            },
        ]
    );
}

/// Every link keeps its target, whatever its scheme; which a client opens
/// is the client's choice.
#[test]
fn every_link_keeps_its_target() {
    let source = "[page](https://example.com) [mail](mailto:ada@example.com) \
                  [sign-in](amux://callback?code=abc) <amux://callback?code=abc>";
    let parsed = blocks(source);
    let links: Vec<_> = paragraph(&parsed[0])
        .iter()
        .filter_map(|run| run.link.clone())
        .collect();
    assert_eq!(
        links,
        [
            "https://example.com",
            "mailto:ada@example.com",
            "amux://callback?code=abc",
            "amux://callback?code=abc",
        ]
    );
    assert!(text(paragraph(&parsed[0])).contains("sign-in"));
}

/// GitHub's reading: a bare web address is a link to itself, less the
/// sentence's punctuation after it.
#[test]
fn a_bare_web_address_is_a_link() {
    let parsed = blocks("See https://example.com/a. Then `http://not.a/link`.");
    let runs = paragraph(&parsed[0]);
    assert_eq!(
        runs[1],
        InlineRun {
            text: "https://example.com/a".into(),
            link: Some("https://example.com/a".into()),
            ..InlineRun::default()
        }
    );
    assert_eq!(runs.iter().filter(|run| run.link.is_some()).count(), 1);
}

#[test]
fn code_in_a_link_links() {
    let parsed = blocks("[`docs`](https://example.com)");
    let runs = paragraph(&parsed[0]);
    assert!(runs[0].code);
    assert_eq!(runs[0].link.as_deref(), Some("https://example.com"));
}

/// A stray asterisk must not blank the sentence around it.
#[test]
fn malformed_inline_markup_falls_back_to_the_literal_text() {
    assert_eq!(text(paragraph(&blocks("a * b")[0])), "a * b");
    assert_eq!(text(paragraph(&blocks("**unclosed")[0])), "**unclosed");
    assert_eq!(text(paragraph(&blocks("`unclosed")[0])), "`unclosed");
}

#[test]
fn a_horizontal_rule_is_a_rule_and_not_a_list() {
    assert_eq!(blocks("---"), vec![ProseBlock::Rule]);
    assert_eq!(blocks("***"), vec![ProseBlock::Rule]);
    assert_eq!(
        blocks("above\n\n---\n\nbelow")[1],
        ProseBlock::Rule,
        "a rule between paragraphs"
    );
}

/// CommonMark's setext heading: a line of `---` straight under a line of
/// text underlines it.
#[test]
fn a_line_underlined_is_a_heading() {
    assert_eq!(
        blocks("Title\n---"),
        vec![ProseBlock::Heading {
            level: 2,
            text: vec![InlineRun::plain("Title")],
        }]
    );
}

/// A plan streams in a few characters at a time, so its next heading is at
/// first only its marks: `##` with no title yet.
#[test]
fn a_plan_streaming_in_is_parsed_while_its_next_heading_is_half_written() {
    let parsed = blocks("## Summary\n\nCreate `README.md` with `UPDATED`.\n\n##");
    assert_eq!(
        parsed[0],
        ProseBlock::Heading {
            level: 2,
            text: vec![InlineRun::plain("Summary")],
        }
    );
    assert_eq!(
        text(paragraph(&parsed[1])),
        "Create README.md with UPDATED."
    );
    assert_eq!(
        parsed[2],
        ProseBlock::Heading {
            level: 2,
            text: vec![],
        }
    );
}

/// `#42` or `#!/bin/sh` at the start of a line is not a heading: a
/// heading's marks are followed by a space.
#[test]
fn a_hash_with_no_space_after_it_starts_a_paragraph_not_a_heading() {
    assert_eq!(text(paragraph(&blocks("#42 is fixed")[0])), "#42 is fixed");
    assert_eq!(text(paragraph(&blocks("#!/bin/sh")[0])), "#!/bin/sh");
}

/// Markup amux does not draw keeps its words.
#[test]
fn html_is_kept_as_its_words() {
    assert_eq!(
        text(paragraph(&blocks("a <kbd>Ctrl</kbd> b")[0])),
        "a <kbd>Ctrl</kbd> b"
    );
    assert_eq!(text(paragraph(&blocks("<details>")[0])), "<details>");
}

#[test]
fn an_image_is_its_words_linking_to_it() {
    let parsed = blocks("![the chart](https://example.com/chart.png)");
    assert_eq!(
        paragraph(&parsed[0]),
        [InlineRun {
            text: "the chart".into(),
            link: Some("https://example.com/chart.png".into()),
            ..InlineRun::default()
        }]
    );
}

#[test]
fn escapes_are_their_characters() {
    assert_eq!(
        text(paragraph(&blocks(r"\*not emphasis\* and 1\. this")[0])),
        "*not emphasis* and 1. this"
    );
}

#[test]
fn an_indented_block_is_code() {
    assert_eq!(
        blocks("para\n\n    indented\n    code"),
        vec![
            ProseBlock::Paragraph {
                text: vec![InlineRun::plain("para")]
            },
            ProseBlock::Code {
                language: String::new(),
                code: "indented\ncode".into(),
                closed: true,
            },
        ]
    );
}

#[test]
fn nothing_but_space_is_no_blocks() {
    assert!(blocks("").is_empty());
    assert!(blocks("  \n\n \t").is_empty());
}

#[test]
fn a_label_reads_its_inline_markdown_alone() {
    assert_eq!(
        inline_runs("Run `cargo test`"),
        [
            InlineRun::plain("Run "),
            InlineRun {
                text: "cargo test".into(),
                code: true,
                ..InlineRun::default()
            },
        ]
    );
    for label in [
        "1. Rust",
        "# 42",
        "- a dash",
        "> quoted",
        "| a | b |",
        "---",
        "12) twelve",
        "* star",
        "```",
    ] {
        assert_eq!(runs_text(&inline_runs(label)), label, "{label:?}");
    }
    assert_eq!(
        inline_runs("**`x`** here")[0],
        InlineRun {
            text: "x".into(),
            strong: true,
            code: true,
            ..InlineRun::default()
        }
    );
    assert!(inline_runs("").is_empty());
    assert_eq!(runs_text(&inline_runs("one\ntwo")), "one\ntwo");
}

#[test]
fn plain_text_reads_each_block_without_its_markup() {
    let parsed = Markdown::parse("## Title\n\n- **one**\n- two\n\n```\ncode\n```", false);
    assert_eq!(parsed.plain_text(), "Title\none\ntwo\ncode");
}

/// A parse is kept by its source, so a row built again for a frame finds
/// the blocks it had.
#[test]
fn a_parse_is_kept_by_its_source() {
    let source = "kept *once* and found again";
    let first = kept(source, false);
    assert!(Arc::ptr_eq(&first, &kept(source, false)));
    assert!(!Arc::ptr_eq(&first, &kept(source, true)));
}

#[test]
fn the_blocks_cross_as_json() {
    let parsed = Markdown::parse("# Hi\n\n- [x] `a`", false);
    let json = serde_json::to_string(&parsed).unwrap();
    assert_eq!(
        json,
        r##"{"source":"# Hi\n\n- [x] `a`","blocks":[{"Heading":{"level":1,"text":[{"text":"Hi","strong":false,"emphasis":false,"strikethrough":false,"code":false,"link":null,"file":null}]}},{"List":{"ordered":false,"start":1,"depth":0,"tight":true,"items":[{"task":true,"blocks":[{"Paragraph":{"text":[{"text":"a","strong":false,"emphasis":false,"strikethrough":false,"code":true,"link":null,"file":null}]}}]}]}}]}"##
    );
    assert_eq!(serde_json::from_str::<Markdown>(&json).unwrap(), parsed);
}

/// A streaming reply keeps only its latest revisions, so a long one
/// arriving in many pieces neither holds every revision nor pushes out the
/// finished parses other rows share.
#[test]
fn streaming_one_long_reply_keeps_finished_parses_and_little_else() {
    let settled = Markdown::parse("A finished reply, read before the stream.", false);
    let mut reply = String::new();
    for piece in 0..1000 {
        reply.push_str(&format!("Piece {piece} of a long answer. "));
        let _ = Markdown::parse(&reply, true);
    }
    let again = Markdown::parse("A finished reply, read before the stream.", false);
    assert!(
        Arc::ptr_eq(&settled.blocks, &again.blocks),
        "the finished parse was pushed out"
    );
    let kept = KEPT.lock().unwrap();
    assert!(kept.streaming.len() <= KEPT_STREAMING);
    let held: usize = kept.streaming.iter().map(|(source, _)| source.len()).sum();
    assert!(
        held <= KEPT_STREAMING * reply.len(),
        "streaming revisions held {held} bytes"
    );
    // The latest revision is the one found again, shared.
    drop(kept);
    assert!(Arc::ptr_eq(
        &Markdown::parse(&reply, true).blocks,
        &Markdown::parse(&reply, true).blocks
    ));
}

/// A bare address is read before emphasis, as GitHub reads it: the
/// characters the parser splits its text at stay the address's.
#[test]
fn a_bare_address_is_whole_where_the_parser_splits_its_text() {
    for url in [
        "https://nextjs.org/docs/_next/static",
        "https://en.wikipedia.org/wiki/Rust_(lang)",
        "https://example.com/~user/page",
        "https://github.com/a/b/blob/main/__init__.py",
    ] {
        let source = format!("See {url} for it.");
        assert_eq!(
            links(&source),
            [(url.to_owned(), url.to_owned())],
            "{source}"
        );
        assert!(
            paragraph(&blocks(&source)[0])
                .iter()
                .all(|run| !run.strong && !run.emphasis),
            "{source} gained emphasis"
        );
    }
    // A parenthesis the address did not open is the sentence's.
    assert_eq!(
        links("(see https://example.com/a)"),
        [(
            "https://example.com/a".to_owned(),
            "https://example.com/a".to_owned()
        )]
    );
    // Emphasis around an address is still emphasis.
    let strong = blocks("**https://example.com**");
    let runs = paragraph(&strong[0]);
    assert_eq!(runs.len(), 1);
    assert!(runs[0].strong);
    assert_eq!(runs[0].link.as_deref(), Some("https://example.com"));
    // Code and a link's own words are left as they are.
    assert_eq!(links("`https://example.com/_x_`"), []);
    assert_eq!(
        links("[the docs https://example.com](https://example.org)"),
        [(
            "the docs https://example.com".to_owned(),
            "https://example.org".to_owned()
        )]
    );
}

/// An email address in angle brackets is written to send mail, so a
/// client that opens only web and mail links opens it.
#[test]
fn an_email_autolink_sends_mail() {
    assert_eq!(
        links("Write to <ada@example.com>."),
        [(
            "ada@example.com".to_owned(),
            "mailto:ada@example.com".to_owned()
        )]
    );
}

/// A badge is an image inside a link: its words link where the link goes,
/// not to the picture.
#[test]
fn an_image_inside_a_link_links_where_the_link_goes() {
    assert_eq!(
        links("[![build passing](https://ci.example.com/badge.svg)](https://ci.example.com/run)"),
        [(
            "build passing".to_owned(),
            "https://ci.example.com/run".to_owned()
        )]
    );
    assert_eq!(
        links("![chart](https://example.com/chart.png)"),
        [(
            "chart".to_owned(),
            "https://example.com/chart.png".to_owned()
        )]
    );
}

/// While a table's delimiter row is still being written, neither it nor
/// its header draws: either would read as a paragraph or a heading first.
#[test]
fn a_streaming_table_waits_for_its_whole_delimiter_row() {
    let intro = vec![ProseBlock::Paragraph {
        text: vec![InlineRun::plain("Here:")],
    }];
    for partial in [
        "Here:\n\n| a | b |",
        "Here:\n\n| a | b |\n",
        "Here:\n\n| a | b |\n|",
        "Here:\n\n| a | b |\n|-",
        "Here:\n\n| a | b |\n|---|",
        "Here:\n\na | b\n--",
        "Here:\n\na | b\n--|",
    ] {
        assert_eq!(streamed(partial), intro, "{partial:?}");
    }
    for whole in [
        "Here:\n\n| a | b |\n|---|---|",
        // Two cells of dashes are a whole delimiter row already.
        "Here:\n\n| a | b |\n|---|-",
        "Here:\n\n| a | b |\n|---|---|\n| 1",
        "Here:\n\na | b\n--|--",
    ] {
        assert!(
            matches!(streamed(whole).last(), Some(ProseBlock::Table { .. })),
            "{whole:?}"
        );
    }
    // A paragraph that only mentions a pipe draws as it streams.
    assert_eq!(
        streamed("Run `a | b` first"),
        vec![ProseBlock::Paragraph {
            text: vec![
                InlineRun::plain("Run "),
                InlineRun {
                    code: true,
                    ..InlineRun::plain("a | b")
                },
                InlineRun::plain(" first"),
            ],
        }]
    );
    // Pipes in a code block being written are its code.
    assert!(matches!(
        streamed("```\n| a | b |")[..],
        [ProseBlock::Code { .. }]
    ));
}

/// A label that reads as a table keeps its words.
#[test]
fn a_label_that_looks_like_a_table_keeps_its_words() {
    assert_eq!(runs_text(&inline_runs("a | b\n--|--")), "a | b\n--|--");
    assert_eq!(runs_text(&inline_runs("| a |\n|---|")), "| a |\n|---|");
}

/// A file is one the run opens, not an address: whether a link leads to it
/// or inline code names it.
#[test]
fn a_file_a_link_or_code_names_is_the_runs_file() {
    let parsed = blocks("[the `wire`](docs/WIRE.md#L4) and `src/main.rs:12`, not `main.rs`");
    let runs = paragraph(&parsed[0]);
    let file = |path: &str, line| {
        Some(FileLink {
            line: Some(line),
            ..FileLink::whole(path)
        })
    };
    let files: Vec<_> = runs
        .iter()
        .map(|run| (&*run.text, run.file.clone()))
        .collect();
    assert_eq!(
        files,
        [
            ("the ", file("docs/WIRE.md", 4)),
            ("wire", file("docs/WIRE.md", 4)),
            (" and ", None),
            ("src/main.rs:12", file("src/main.rs", 12)),
            (", not ", None),
            ("main.rs", None),
        ]
    );
    assert!(runs.iter().all(|run| run.link.is_none()));
}

/// A link around code says where it goes, whatever the code names.
#[test]
fn code_in_a_link_opens_what_the_link_does() {
    let parsed = blocks("[`src/main.rs`](https://example.com)");
    let runs = paragraph(&parsed[0]);
    assert_eq!(runs[0].link.as_deref(), Some("https://example.com"));
    assert_eq!(runs[0].file, None);
}
