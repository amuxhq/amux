//! Each language's lexer colours a representative snippet: the tokens a
//! reader looks for (keywords, names being defined, types, literals,
//! comments) come out as their kinds, and line-by-line highlighting via
//! `highlight_line` matches whole-block highlighting byte-for-byte.

use TokenKind::*;

use super::*;

/// The block's spans that carry a colour, line by line.
fn coloured(language: Language, code: &str) -> Vec<(std::string::String, TokenKind)> {
    let block = highlight(code, Some(language));
    assert_eq!(
        block.len(),
        code.lines().count(),
        "{language:?} keeps the code's lines"
    );
    let mut out = Vec::new();
    for (spans, source) in block.iter().zip(code.lines()) {
        let mut rebuilt = std::string::String::new();
        for span in spans {
            let text = &source[span.start as usize..span.end as usize];
            rebuilt.push_str(text);
            if span.kind != Plain && !text.trim().is_empty() {
                out.push((text.trim().to_owned(), span.kind));
            }
        }
        assert_eq!(
            rebuilt, source,
            "{language:?} keeps every character of the line"
        );
    }
    out
}

#[track_caller]
fn assert_kinds(language: Language, code: &str, expected: &[(&str, TokenKind)]) {
    let runs = coloured(language, code);
    for (text, kind) in expected {
        assert!(
            // Neighbours of one kind share a run: `pub struct`.
            runs.iter().any(|(run, run_kind)| run_kind == kind
                && (run == text || run.split(' ').any(|word| word == *text))),
            "{language:?}: expected {text:?} as {kind:?}; coloured runs: {runs:?}"
        );
    }
}

#[test]
fn plain_lines_match_str_lines() {
    assert!(highlight("", None).is_empty());
    for code in [
        "",
        "\n",
        "a",
        "a\n",
        "a\n\n",
        "\n\nb",
        "x\r\ny",
        "a\r\n\nb\n",
    ] {
        let hl = highlight(code, None);
        assert_eq!(hl.len(), code.lines().count(), "{code:?}");
        for (spans, line) in hl.iter().zip(code.lines()) {
            if line.is_empty() {
                assert!(spans.is_empty());
            } else {
                assert_eq!(spans.len(), 1);
                assert_eq!(spans[0].kind, Plain);
                assert_eq!(&line[spans[0].start as usize..spans[0].end as usize], line);
            }
        }
    }
}

#[test]
fn diff_is_coloured_by_its_prefixes() {
    let diff_runs = |code: &str| -> Vec<Vec<(std::string::String, TokenKind)>> {
        let hl = highlight(code, Some(Language::Diff));
        hl.iter()
            .zip(code.lines())
            .map(|(spans, line)| {
                spans
                    .iter()
                    .map(|s| (line[s.start as usize..s.end as usize].to_owned(), s.kind))
                    .collect()
            })
            .collect()
    };

    let code = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n keep\n-old\n+new\n--- removed dashes\n\
                diff --git a/y b/y\n--- a/y\n+++ b/y\n@@ -1 +1 @@\n-y\n";
    let got = diff_runs(code);
    let expected: Vec<Vec<(&str, TokenKind)>> = vec![
        vec![("diff --git a/x b/x", Plain)],
        vec![("--- a/x", Plain)],
        vec![("+++ b/x", Plain)],
        vec![("@@ -1,2 +1,2 @@", Plain)],
        vec![(" keep", Plain)],
        vec![("-old", Deleted)],
        vec![("+new", Inserted)],
        vec![("--- removed dashes", Deleted)],
        vec![("diff --git a/y b/y", Plain)],
        vec![("--- a/y", Plain)],
        vec![("+++ b/y", Plain)],
        vec![("@@ -1 +1 @@", Plain)],
        vec![("-y", Deleted)],
    ];
    let got_ref: Vec<Vec<(&str, TokenKind)>> = got
        .iter()
        .map(|l| l.iter().map(|(t, k)| (t.as_str(), *k)).collect())
        .collect();
    assert_eq!(got_ref, expected);

    // Counted hunk with SQL `--` and `++` lines followed by a new file header
    let code = "--- a/q.sql\n+++ b/q.sql\n@@ -1,2 +1,2 @@\n--- old note\n+++ new note\n select 1;\n\\ No newline at end of file\n--- a/r.sql\n+++ b/r.sql\n";
    let got = diff_runs(code);
    let got_ref: Vec<Vec<(&str, TokenKind)>> = got
        .iter()
        .map(|l| l.iter().map(|(t, k)| (t.as_str(), *k)).collect())
        .collect();
    assert_eq!(
        got_ref,
        vec![
            vec![("--- a/q.sql", Plain)],
            vec![("+++ b/q.sql", Plain)],
            vec![("@@ -1,2 +1,2 @@", Plain)],
            vec![("--- old note", Deleted)],
            vec![("+++ new note", Inserted)],
            vec![(" select 1;", Plain)],
            vec![("\\ No newline at end of file", Plain)],
            vec![("--- a/r.sql", Plain)],
            vec![("+++ b/r.sql", Plain)],
        ]
    );

    let got = diff_runs("@@\n--- a\n+++ b\n-x\n");
    let got_ref: Vec<Vec<(&str, TokenKind)>> = got
        .iter()
        .map(|l| l.iter().map(|(t, k)| (t.as_str(), *k)).collect())
        .collect();
    assert_eq!(
        got_ref,
        vec![
            vec![("@@", Plain)],
            vec![("--- a", Plain)],
            vec![("+++ b", Plain)],
            vec![("-x", Deleted)],
        ]
    );
}

#[test]
fn rust() {
    let code = "/// Docs.\n#[derive(Debug)]\npub struct Store { path: PathBuf }\nimpl Store {\n    fn open(&self, n: u32) -> Option<String> {\n        let s = format!(\"{}\", n * 2);\n        // note\n        const MAX: usize = 3;\n        Some(s.to_string())\n    }\n}\n";
    assert_kinds(
        Language::Rust,
        code,
        &[
            ("/// Docs.", Comment),
            ("derive", Attribute),
            ("Debug", Type),
            ("path", Property),
            ("n", Parameter),
            ("s", Variable),
            ("pub", Keyword),
            ("struct", Keyword),
            ("Store", Type),
            ("fn", Keyword),
            ("open", Function),
            ("self", Receiver),
            ("u32", Type),
            ("format!", Function),
            ("\"{}\"", String),
            ("2", Number),
            ("// note", Comment),
            ("MAX", Constant),
            ("to_string", Function),
        ],
    );
}

#[test]
fn swift() {
    let code = "import SwiftUI\n// note\nstruct ContentView: View {\n    @State var count = 0\n    func tap(_ n: Int) -> String {\n        let s = \"n \\(n)\"\n        return s.uppercased()\n    }\n}\n";
    assert_kinds(
        Language::Swift,
        code,
        &[
            ("import", Keyword),
            ("// note", Comment),
            ("struct", Keyword),
            ("ContentView", Type),
            ("SwiftUI", Module),
            ("@State", Attribute),
            ("count", Variable),
            ("var", Keyword),
            ("0", Number),
            ("func", Keyword),
            ("tap", Function),
            ("Int", Type),
            ("n", Parameter),
            ("\"n", String),
            ("\\(", Escape),
            ("uppercased", Function),
        ],
    );
}

#[test]
fn typescript() {
    let code = "import { x } from \"./x\";\ninterface Point { x: number; y: string }\nexport function add(a: number, b: number): number {\n  // sum\n  return a + b + 1.5;\n}\nconst p = new Map<string, Point>();\n";
    assert_kinds(
        Language::TypeScript,
        code,
        &[
            ("import", Keyword),
            ("\"./x\"", String),
            ("interface", Keyword),
            ("Point", Type),
            ("number", Type),
            ("add", Function),
            ("// sum", Comment),
            ("1.5", Number),
            ("Map", Type),
            ("x", Property),
            ("a", Parameter),
            ("a", Variable),
        ],
    );
}

#[test]
fn tsx() {
    let code = "export const App = ({ name }: Props) => {\n  return <div className=\"app\">{name}</div>;\n};\n";
    assert_kinds(
        Language::Tsx,
        code,
        &[
            ("export", Keyword),
            ("Props", Type),
            ("App", Function),
            ("name", Parameter),
            ("div", Tag),
            ("className", Attribute),
            ("\"app\"", String),
        ],
    );
}

#[test]
fn javascript() {
    let code = "const fs = require('fs');\nclass A extends B {\n  run(x) { return `v ${x}`; }\n}\nconsole.log(true, null, 42); // done\n";
    assert_kinds(
        Language::JavaScript,
        code,
        &[
            ("const", Keyword),
            ("require", Function),
            ("'fs'", String),
            ("class", Keyword),
            ("A", Type),
            ("run", Function),
            ("`v", String),
            ("x", Parameter),
            ("true", Constant),
            ("42", Number),
            ("// done", Comment),
        ],
    );
    // An interpolation is code, not part of its string.
    assert_eq!(
        coloured(Language::JavaScript, "`v ${x}`\n"),
        [
            ("`v".to_owned(), String),
            ("${".to_owned(), Escape),
            ("x".to_owned(), Variable),
            ("}".to_owned(), Escape),
            ("`".to_owned(), String),
        ]
    );
}

#[test]
fn python() {
    let code = "import os\n@cache\ndef f(x: int) -> str:\n    \"\"\"Doc.\"\"\"\n    if x is None:\n        return f\"{x}\"\n    return str(len([1, 2.0, True]))  # c\nclass C(Base):\n    pass\n";
    assert_kinds(
        Language::Python,
        code,
        &[
            ("import", Keyword),
            ("os", Module),
            ("@cache", Attribute),
            ("x", Parameter),
            ("def", Keyword),
            ("f", Function),
            ("int", Type),
            ("\"\"\"Doc.\"\"\"", String),
            ("None", Constant),
            ("len", Function),
            ("2.0", Number),
            ("True", Constant),
            ("# c", Comment),
            ("class", Keyword),
            ("C", Type),
        ],
    );
}

#[test]
fn go() {
    let code = "package main\nimport \"fmt\"\ntype T struct { N int }\nfunc (t *T) Run(n int) error {\n\t// c\n\tfmt.Println(n, true, nil)\n\treturn nil\n}\n";
    assert_kinds(
        Language::Go,
        code,
        &[
            ("package", Keyword),
            ("\"fmt\"", String),
            ("struct", Keyword),
            ("T", Type),
            ("func", Keyword),
            ("Run", Function),
            ("error", Type),
            ("// c", Comment),
            ("Println", Function),
            ("n", Parameter),
            ("true", Constant),
        ],
    );
}

#[test]
fn shell() {
    let code = "#!/bin/bash\nset -e\nfor f in *.rs; do\n  echo \"$f\" 42 # c\ndone\nexport X=$(pwd)\nfunction go() { ls -la; }\n";
    assert_kinds(
        Language::Shell,
        code,
        &[
            ("#!/bin/bash", Comment),
            ("for", Keyword),
            ("do", Keyword),
            ("echo", Function),
            ("# c", Comment),
            ("export", Keyword),
            ("function", Keyword),
            ("f", Variable),
            ("$f", Variable),
            ("X", Variable),
            ("-la", Parameter),
            ("go", Function),
        ],
    );
}

#[test]
fn json() {
    let code = "{\n  \"name\": \"amux\",\n  \"n\": 1.5,\n  \"ok\": true,\n  \"x\": null\n}\n";
    assert_kinds(
        Language::Json,
        code,
        &[
            ("\"name\"", Property),
            ("\"amux\"", String),
            ("1.5", Number),
            ("true", Constant),
            ("null", Constant),
        ],
    );
}

#[test]
fn yaml() {
    let code = "# c\nname: ci\non: [push]\njobs:\n  test:\n    runs-on: macos-15\n    steps:\n      - run: just test\n        timeout: 30\n";
    assert_kinds(
        Language::Yaml,
        code,
        &[
            ("# c", Comment),
            ("name", Property),
            ("ci", String),
            ("runs-on", Property),
            ("just test", String),
            ("30", Number),
        ],
    );
}

#[test]
fn toml() {
    let code = "# c\n[package]\nname = \"amux\"\nlto = true\nn = 3\n";
    assert_kinds(
        Language::Toml,
        code,
        &[
            ("# c", Comment),
            ("package", Type),
            ("name", Property),
            ("\"amux\"", String),
            ("true", Constant),
            ("3", Number),
        ],
    );
    // The `=` is not part of the key.
    let line = "a = 1";
    let block = highlight("a = 1\n", Some(Language::Toml));
    let equals = block
        .line(0)
        .iter()
        .find(|s| line[s.start as usize..s.end as usize].contains('='))
        .expect("the line has its =");
    assert_eq!(equals.kind, Operator);
}

#[test]
fn c() {
    let code = "#include <stdio.h>\n#define N 3\nstatic int add(int a, int b) { return a + b; }\nint main(void) {\n  // c\n  printf(\"%d\\n\", add(1, 2));\n  return NULL;\n}\n";
    assert_kinds(
        Language::C,
        code,
        &[
            ("#include", Keyword),
            ("<stdio.h>", String),
            ("static", Keyword),
            ("int", Type),
            ("add", Function),
            ("// c", Comment),
            ("printf", Function),
            ("\"%d", String),
            ("\\n", Escape),
            ("a", Parameter),
            ("a", Variable),
            ("1", Number),
            ("NULL", Constant),
        ],
    );
}

#[test]
fn cpp() {
    let code = "#include <vector>\nnamespace amux {\ntemplate <typename T>\nclass Box : public Base {\n public:\n  auto get() const -> T { return std::move(value_); }\n  // c\n  bool ok = true;\n};\n}\n";
    assert_kinds(
        Language::Cpp,
        code,
        &[
            ("#include", Keyword),
            ("namespace", Keyword),
            ("template", Keyword),
            ("class", Keyword),
            ("Box", Type),
            ("get", Function),
            ("move", Function),
            ("// c", Comment),
            ("bool", Type),
            ("amux", Module),
            ("std", Module),
            ("true", Constant),
        ],
    );
}

#[test]
fn java() {
    let code = "package a;\nimport java.util.List;\n@Override\npublic class Main extends Base {\n  public static void main(String[] args) {\n    // c\n    System.out.println(\"hi\" + 42 + true);\n  }\n}\n";
    assert_kinds(
        Language::Java,
        code,
        &[
            ("package", Keyword),
            ("@Override", Attribute),
            ("util", Module),
            ("args", Parameter),
            ("out", Property),
            ("public", Keyword),
            ("Main", Type),
            ("void", Type),
            ("main", Function),
            ("// c", Comment),
            ("println", Function),
            ("\"hi\"", String),
            ("42", Number),
        ],
    );
}

#[test]
fn kotlin() {
    let code = "package a.b\nimport a.c.Thing\n@Composable\ndata class Box(val size: Int = 2) : Base() {\n  // c\n  fun open(name: String): Int? {\n    if (size is Int) return lookup(name)\n    val s = \"n $name ${size + 1.5}\"\n    return null\n  }\n  companion object { const val MARK = 'x' }\n}\nfun fill(init: Int, fields: List<Int>) { for (field in fields) init.plus(field) }\n";
    assert_kinds(
        Language::Kotlin,
        code,
        &[
            ("package", Keyword),
            ("import", Keyword),
            ("a", Module),
            ("@Composable", Attribute),
            ("size", Parameter),
            ("size", Variable),
            ("name", Parameter),
            ("init", Parameter),
            ("init", Variable),
            ("MARK", Constant),
            ("field", Variable),
            ("data", Keyword),
            ("class", Keyword),
            ("Box", Type),
            ("val", Keyword),
            ("Int", Type),
            ("2", Number),
            ("// c", Comment),
            ("fun", Keyword),
            ("open", Function),
            ("is", Keyword),
            ("return", Keyword),
            ("lookup", Function),
            ("\"n", String),
            ("$", Escape),
            ("1.5", Number),
            ("null", Constant),
            ("companion", Keyword),
            ("'x'", String),
            ("plus", Function),
        ],
    );
}

#[test]
fn html() {
    let code = "<!DOCTYPE html>\n<html lang=\"en\">\n<!-- c -->\n<script>const x = 1;</script>\n<style>body { color: red; }</style>\n</html>\n";
    assert_kinds(
        Language::Html,
        code,
        &[
            ("html", Tag),
            ("lang", Attribute),
            ("\"en\"", String),
            ("<!-- c -->", Comment),
            ("const", Keyword),
            ("1", Number),
            ("body", Tag),
        ],
    );
}

#[test]
fn an_attribute_may_begin_with_a_mark() {
    assert_kinds(
        Language::Html,
        "<a @click=\"go\" :class=\"c\">x</a>",
        &[("@click", Attribute), (":class", Attribute)],
    );
}

#[test]
fn code_nested_without_end_does_not_exhaust_the_stack() {
    for (language, opening) in [
        (Language::TypeScript, "`${"),
        (Language::Tsx, "<a b={"),
        (Language::Kotlin, "\"${"),
        (Language::Shell, "$("),
        (Language::Rust, "#["),
    ] {
        assert_span_invariants(language, &opening.repeat(20_000));
    }
}

#[test]
fn css() {
    let code = "@media (max-width: 600px) {\n  .a > #b:hover { color: #fff; margin: 0 4px; }\n}\n/* c */\n";
    assert_kinds(
        Language::Css,
        code,
        &[
            ("@media", Keyword),
            ("max-width", Property),
            (".a", Attribute),
            (":hover", Function),
            ("color", Property),
            ("#fff", Number),
            ("600px", Number),
            ("/* c */", Comment),
        ],
    );
}

#[test]
fn markdown() {
    let code = "# Title\n\nSome `code` and [a link](https://x.y).\n\n```rust\nfn x() {}\n```\n";
    assert_kinds(
        Language::Markdown,
        code,
        &[
            ("Title", Keyword),
            ("`code`", String),
            ("```rust", String),
            ("```", String),
        ],
    );
    // A fence's code is drawn plain.
    let runs = coloured(Language::Markdown, code);
    assert!(
        !runs.iter().any(|(text, _)| text.contains("fn x")),
        "{runs:?}"
    );
}

/// What each marked word is: `name‹p›` in `code`, which is lexed without
/// its marks.
#[track_caller]
fn assert_marked(language: Language, marked: &str) {
    let mut code = std::string::String::new();
    let mut expected = Vec::new();
    for (at, part) in marked.split('‹').enumerate() {
        let part = match part.split_once('›') {
            Some((mark, rest)) if at > 0 => {
                let word = code
                    .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                    .map_or(0, |before| before + 1);
                expected.push((word..code.len(), mark.to_owned()));
                rest
            }
            _ => part,
        };
        code.push_str(part);
    }
    assert_span_invariants(language, &code);
    let block = highlight(&code, Some(language));
    let mut line_start = 0;
    for (spans, line) in block.iter().zip(code.lines()) {
        for (word, mark) in &expected {
            if !(line_start..line_start + line.len()).contains(&word.start) {
                continue;
            }
            let at = (word.start - line_start) as u32;
            let span = spans
                .iter()
                .find(|span| (span.start..span.end).contains(&at))
                .expect("every byte of a line is in a span");
            assert_eq!(
                &format!("{:?}", span.kind),
                mark,
                "{language:?}: {:?} in {line:?}",
                &code[word.clone()]
            );
        }
        line_start += line.len() + 1;
    }
}

#[test]
fn rust_names_are_told_apart() {
    assert_marked(
        Language::Rust,
        "use std‹Module›::io‹Module›::{self‹Receiver›, Read‹Type›};
#[arg‹Attribute›(long‹Property›, requires‹Property› = \"qr\")]
fn open<F: Fn(i32) -> T>(&self‹Receiver›, n‹Parameter›: u32, f: F) {
    let total‹Variable›: u64 = rows‹Variable›.iter‹Function›().map(|x‹Parameter›| x‹Variable›.len‹Property›).sum();
    let store = Store‹Type› { size‹Property›: n‹Variable› * 2 };
    std‹Module›::mem‹Module›::swap‹Function›(a, b);
}
fn many(
    &self,
    first‹Parameter›: HashMap<String, u32‹Type›>, // a comment keeps the place
    mut second‹Parameter›: impl Fn(u32) -> bool,
) {
    first‹Variable›
}
",
    );
}

#[test]
fn script_names_are_told_apart() {
    assert_marked(
        Language::TypeScript,
        "const send‹Function› = async ({ name‹Parameter›, id }: Props): Promise<void> => {
  const [state‹Variable›] = useState‹Function›<string‹Type› | null‹Constant›>(null);
  items‹Variable›.map((item‹Parameter›, i‹Parameter›) => item‹Variable›.value‹Property›);
  return { type‹Property›: kind, count };
};
class Store {
  async get‹Function›(key‹Parameter›: string) { return this‹Receiver›.map‹Property›; }
}
",
    );
    // A line of words among tags is text, whatever it says.
    assert_marked(
        Language::Tsx,
        "const a‹Variable› = (
  <Note‹Type›
    title‹Attribute›={title‹Variable›}
  >
    if‹Plain› you <b‹Tag›>return‹Plain›</b>, we {verb‹Variable›} for‹Plain› you
    while‹Plain› away
  </Note>
);
const b‹Variable› = 1;
",
    );
}

#[test]
fn names_are_told_apart_by_where_a_language_puts_its_types() {
    assert_marked(
        Language::Go,
        "type Store struct {
\tBody‹Property› io‹Module›.Reader‹Type›
}
func (s‹Parameter› *Store‹Type›) Run‹Function›(ctx‹Parameter› context‹Module›.Context‹Type›, a‹Parameter›, b‹Parameter› int) error‹Type› {
\treturn s‹Variable›.load‹Function›(r‹Variable›.Body‹Property›, Options‹Type›{Name‹Property›: a})
}
",
    );
    assert_marked(
        Language::C,
        "int add(const char *name‹Parameter›, size_t n‹Parameter›) { return add(a * b‹Variable›, f->count‹Property›); }\n",
    );
    assert_marked(
        Language::CSharp,
        "public string Name‹Property› { get; set; }\nvoid Run‹Function›(int size‹Parameter›) { this‹Receiver›.Name‹Property› = size; }\n",
    );
    assert_marked(
        Language::Python,
        "class Store(Base):
    path‹Property›: Path‹Type›
    size‹Property›: int = 0
def put(
    self‹Receiver›,
    key‹Parameter›: dict[str, int‹Type›],
    *args‹Parameter›,
):
    run(key‹Variable›, timeout‹Parameter›=30, by=lambda a‹Parameter›: a‹Variable›.size‹Property›)
",
    );
    assert_marked(
        Language::Swift,
        "func tap(_ n: Int, with names‹Parameter›: [String: Int]) {
    rows.map‹Function› { row‹Parameter› in row‹Variable›.name‹Property› }
    Text‹Type›(name).font(.system(size‹Parameter›: 12, weight: .bold‹Property›))
}
",
    );
}

#[test]
fn a_shell_command_goes_on_over_lines() {
    assert_marked(
        Language::Shell,
        "git‹Function› commit‹String› \\
  file‹String›
out‹Variable›=$(awk‹Function› '
  if‹String› (x) {}
' \"$file‹Variable›\")
echo‹Function› done
",
    );
    assert_marked(
        Language::Dockerfile,
        "RUN‹Keyword› apt‹Function› update && \\
  apt‹Function› install \\
  curl‹String›
EXPOSE‹Keyword› 80
",
    );
}

// ---------------------------------------------------------------------------
// New languages (16)
// ---------------------------------------------------------------------------

#[test]
fn new_languages_highlight_representative_snippets() {
    assert_kinds(
        Language::Sql,
        "-- query\nSELECT id, name FROM users WHERE active = true AND age > 21 AND tag = 'a';\n",
        &[
            ("-- query", Comment),
            ("SELECT", Keyword),
            ("FROM", Keyword),
            ("true", Constant),
            ("21", Number),
            ("'a'", String),
        ],
    );
    assert_kinds(
        Language::Ruby,
        "# note\nclass Store\n  def open(path)\n    \"hi #{path}\"\n  end\nend\n",
        &[
            ("# note", Comment),
            ("class", Keyword),
            ("Store", Type),
            ("def", Keyword),
            ("open", Function),
            ("end", Keyword),
        ],
    );
    assert_kinds(
        Language::Protobuf,
        "// api\nsyntax = \"proto3\";\nmessage Blob { string name = 1; uint64 size = 2; }\n",
        &[
            ("// api", Comment),
            ("syntax", Keyword),
            ("\"proto3\"", String),
            ("message", Keyword),
            ("Blob", Type),
            ("string", Type),
            ("uint64", Type),
            ("1", Number),
        ],
    );
    assert_kinds(
        Language::Zig,
        "// zig\npub fn add(a: u32, b: u32) u32 {\n    return @as(u32, a + b);\n}\n",
        &[
            ("// zig", Comment),
            ("pub", Keyword),
            ("fn", Keyword),
            ("add", Function),
            ("u32", Type),
            ("@as", Function),
        ],
    );
    assert_kinds(
        Language::CSharp,
        "// cs\npublic record Store(int Size) {\n    public string Name() => \"ok\";\n}\n",
        &[
            ("// cs", Comment),
            ("public", Keyword),
            ("record", Keyword),
            ("Store", Type),
            ("int", Type),
            ("string", Type),
            ("Name", Function),
            ("\"ok\"", String),
        ],
    );
    assert_kinds(
        Language::Php,
        "<?php\n// php\nclass Store {\n    public function open(): string { return 'ok'; }\n}\n",
        &[
            ("<?php", Keyword),
            ("// php", Comment),
            ("class", Keyword),
            ("Store", Type),
            ("function", Keyword),
            ("open", Function),
            ("string", Type),
            ("'ok'", String),
        ],
    );
    assert_kinds(
        Language::Lua,
        "-- lua\nlocal function add(a, b)\n  return a + b + 1\nend\n",
        &[
            ("-- lua", Comment),
            ("local", Keyword),
            ("function", Keyword),
            ("add", Function),
            ("1", Number),
            ("end", Keyword),
        ],
    );
    assert_kinds(
        Language::Elixir,
        "# ex\ndefmodule Store do\n  @limit 42\n  def open(x), do: :ok\nend\n",
        &[
            ("# ex", Comment),
            ("defmodule", Keyword),
            ("Store", Type),
            ("@limit", Attribute),
            ("42", Number),
            ("def", Keyword),
            ("open", Function),
            (":ok", Constant),
        ],
    );
    assert_kinds(
        Language::Scala,
        "// sc\ncase class Blob(name: String, size: Int)\ndef open(): Boolean = true\n",
        &[
            ("// sc", Comment),
            ("case", Keyword),
            ("class", Keyword),
            ("Blob", Type),
            ("String", Type),
            ("def", Keyword),
            ("open", Function),
            ("true", Constant),
        ],
    );
    assert_kinds(
        Language::GraphQL,
        "# gql\ntype User {\n  id: ID!\n  name: String\n}\n",
        &[
            ("# gql", Comment),
            ("type", Keyword),
            ("User", Type),
            ("ID", Type),
            ("String", Type),
        ],
    );
    assert_kinds(
        Language::Hcl,
        "# tf\nresource \"aws_s3_bucket\" \"blobs\" {\n  force_destroy = true\n}\n",
        &[
            ("# tf", Comment),
            ("resource", Keyword),
            ("\"aws_s3_bucket\"", String),
            ("true", Constant),
        ],
    );
    assert_kinds(
        Language::Nix,
        "# nix\nlet x = 42; in { name = \"amux\"; ok = true; }\n",
        &[
            ("# nix", Comment),
            ("let", Keyword),
            ("42", Number),
            ("in", Keyword),
            ("\"amux\"", String),
            ("true", Constant),
        ],
    );
    assert_kinds(
        Language::Makefile,
        "# build\nCC := clang\nbuild: main.c\n\t$(CC) -o app main.c\n",
        &[
            ("# build", Comment),
            ("CC", Variable),
            ("build", Function),
            ("$(CC)", Variable),
        ],
    );
    assert_kinds(
        Language::Xml,
        "<?xml version=\"1.0\"?>\n<!-- note -->\n<svg viewBox=\"0 0 10 10\"/>\n",
        &[
            ("xml", Keyword),
            ("version", Attribute),
            ("\"1.0\"", String),
            ("<!-- note -->", Comment),
            ("svg", Tag),
            ("viewBox", Attribute),
        ],
    );
    assert_kinds(
        Language::Dockerfile,
        "# image\nFROM rust:1.80 AS builder\nEXPOSE 8080\nRUN echo \"hi\"\n",
        &[
            ("# image", Comment),
            ("FROM", Keyword),
            ("AS", Keyword),
            ("EXPOSE", Keyword),
            ("8080", Number),
            ("RUN", Keyword),
            ("\"hi\"", String),
        ],
    );
    assert_kinds(
        Language::Ini,
        "; config\n[server]\nport = 8080\nhost = \"localhost\"\n",
        &[
            ("; config", Comment),
            ("server", Type),
            ("port", Property),
            ("8080", Number),
            ("host", Property),
            ("\"localhost\"", String),
        ],
    );
}

#[test]
fn highlight_line_matches_whole_block_across_all_languages() {
    let samples: &[(Language, &str)] = &[
        (
            Language::Rust,
            "/* outer\n /* nested */\n still comment */\nlet s = r#\"line 1\nline 2\"#;\nfn ok() {}\n",
        ),
        (
            Language::Swift,
            "/* outer\n/* inner */\nend */\nlet s = \"\"\"\nhello \\(x)\nworld\n\"\"\"\n",
        ),
        (
            Language::TypeScript,
            "/* multi\nline */\nconst t = `a\n${x + 1}\nb`;\n",
        ),
        (
            Language::Tsx,
            "export const A = () => (\n  <div className=\"x\">{1}</div>\n);\n",
        ),
        (
            Language::JavaScript,
            "/* c1\nc2 */\nconst s = `hello\n${name}\nworld`;\n",
        ),
        (
            Language::Python,
            "def f():\n    \"\"\"doc\n    line 2\"\"\"\n    return 1\n",
        ),
        (Language::Go, "/* c\nc */\nconst s = `a\nb`\nfunc f() {}\n"),
        (
            Language::Shell,
            "cat <<EOF\nhello world\nEOF\necho 'multi\nline'\n",
        ),
        (Language::Json, "{\n  /* c\n  c */\n  \"a\": 1\n}\n"),
        (
            Language::Yaml,
            "desc: |\n  line one\n  line two\nnext: 42\n",
        ),
        (
            Language::Toml,
            "s = \"\"\"\nline 1\nline 2\n\"\"\"\nn = 1\n",
        ),
        (Language::C, "/* c1\nc2 */\nint main(void) { return 0; }\n"),
        (
            Language::Cpp,
            "const char* s = R\"tag(a\nb)tag\";\n/* c\nc */\nint x = 1;\n",
        ),
        (
            Language::Java,
            "/* c\nc */\nString s = \"\"\"\na\nb\n\"\"\";\n",
        ),
        (
            Language::Kotlin,
            "/* outer /* inner */\nstill */\nval s = \"\"\"\na\nb\n\"\"\"\n",
        ),
        (
            Language::Html,
            "<!-- c1\nc2 -->\n<script>\nconst x = 1;\n</script>\n<style>\nbody {\n  color: #fff;\n}\n</style>\n",
        ),
        (
            Language::Css,
            "/* c1\nc2 */\nbody {\n  color: #fff;\n  margin: 4px;\n}\n",
        ),
        (
            Language::Markdown,
            "# Heading\n\n```rust\nfn main() {}\n```\n\nBack to `inline`.\n",
        ),
        (
            Language::Diff,
            "--- a/f\n+++ b/f\n@@ -1,1 +1,1 @@\n-old\n+new\n",
        ),
        (
            Language::Sql,
            "CREATE FUNCTION f() RETURNS text AS $$line 1\nline 2$$ LANGUAGE sql;\n",
        ),
        (Language::Ruby, "=begin\ncomment\n=end\ndef hi\n  1\nend\n"),
        (
            Language::Protobuf,
            "/* c1\nc2 */\nmessage M { int32 a = 1; }\n",
        ),
        (
            Language::Zig,
            "const s =\n    \\\\line 1\n    \\\\line 2\n;\n",
        ),
        (
            Language::CSharp,
            "/* c\nc */\nvar s = \"\"\"\na\nb\n\"\"\";\n",
        ),
        (Language::Php, "<?php\n/* c\nc */\necho 'hi';\n"),
        (
            Language::Lua,
            "--[=[\nblock comment\n]=]\nlocal s = [[\na\nb\n]]\n",
        ),
        (
            Language::Elixir,
            "@doc \"\"\"\nline 1\nline 2\n\"\"\"\ndef f, do: 1\n",
        ),
        (
            Language::Scala,
            "/* outer /* inner */\nstill */\nval s = \"\"\"\na\nb\n\"\"\"\n",
        ),
        (
            Language::GraphQL,
            "\"\"\"\ndoc\n\"\"\"\ntype Query { id: ID! }\n",
        ),
        (Language::Hcl, "locals {\n  s = <<EOF\nhello\nEOF\n}\n"),
        (Language::Nix, "/* c\nc */\nlet s = ''\n  hello\n''; in s\n"),
        (Language::Makefile, "all:\n\techo hi\n"),
        (
            Language::Xml,
            "<!-- c\nc -->\n<root><![CDATA[\na < b\n]]></root>\n",
        ),
        (
            Language::Dockerfile,
            "RUN echo a \\\n  && echo b\nEXPOSE 80\n",
        ),
        (Language::Ini, "[s]\na = 1\n"),
    ];

    assert_eq!(
        samples.len(),
        Language::ALL.len(),
        "every Language variant has a streaming equivalence sample"
    );

    for &(lang, code) in samples {
        let whole = highlight(code, Some(lang));
        let mut state = LineState::default();
        let mut buf = Vec::new();
        for (idx, line) in code.lines().enumerate() {
            state = highlight_line(line, Some(lang), state, &mut buf);
            assert_eq!(
                buf.as_slice(),
                whole.line(idx),
                "{lang:?} line {idx} ({line:?}) diverged between highlight_line and highlight"
            );
        }
    }
}

#[test]
fn analyze_matches_highlight_and_definitions() {
    let code = include_str!("../testdata/definitions/sample.rs");
    let analysis = analyze(code, Some(Language::Rust));
    assert_eq!(analysis.lines, highlight(code, Some(Language::Rust)));
    assert_eq!(
        analysis.definitions,
        Definitions::of(code, Some(Language::Rust))
    );
}

fn assert_span_invariants(lang: Language, code: &str) {
    let hl = highlight(code, Some(lang));
    for (idx, line) in code.lines().enumerate() {
        let spans = hl.line(idx);
        let mut cursor = 0u32;
        let mut prev_kind: Option<TokenKind> = None;
        for sp in spans {
            assert_eq!(
                sp.start, cursor,
                "{lang:?} line {idx} ({line:?}): gap or overlap in {spans:?}"
            );
            assert!(
                sp.end > sp.start,
                "{lang:?} line {idx} ({line:?}): empty span in {spans:?}"
            );
            assert!(
                line.is_char_boundary(sp.start as usize) && line.is_char_boundary(sp.end as usize),
                "{lang:?} line {idx} ({line:?}): non-UTF8 boundary in {spans:?}"
            );
            assert_ne!(
                prev_kind,
                Some(sp.kind),
                "{lang:?} line {idx} ({line:?}): unmerged adjacent same-kind spans in {spans:?}"
            );
            cursor = sp.end;
            prev_kind = Some(sp.kind);
        }
        assert_eq!(
            cursor as usize,
            line.len(),
            "{lang:?} line {idx} ({line:?}): incomplete coverage in {spans:?}"
        );
    }
}

#[test]
fn review_regressions_lexing_and_span_invariants() {
    // 1. Unclosed interpolations & JSX expressions ending with multi-byte UTF-8 must not panic.
    let utf8_unclosed: &[(Language, &str)] = &[
        (Language::Swift, "\"\\(λ"),
        (Language::Swift, "\"\"\"\n\\(λ\n\"\"\""),
        (Language::Kotlin, "\"${λ"),
        (Language::Kotlin, "\"\"\"\n${λ\n\"\"\""),
        (Language::Ruby, "\"#{λ"),
        (Language::Hcl, "\"${λ"),
        (Language::JavaScript, "`${λ"),
        (Language::Tsx, "<Foo bar={λ"),
    ];
    for &(lang, code) in utf8_unclosed {
        assert_span_invariants(lang, code);
    }

    // 2. Indented Swift raw strings / bare `#`, unclosed INI `[`, adjacent JSONC `/*a*//*b*/`.
    assert_span_invariants(Language::Swift, "    #\"hello\"#\n    #\n");
    assert_span_invariants(Language::Ini, "[unclosed\n[ok]\na = 1\n");
    assert_span_invariants(Language::Json, "/*a*//*b*/{\"k\": 1}\n");

    // 3. Kotlin generic / extension functions & Ruby `def self.foo`.
    assert_kinds(
        Language::Kotlin,
        "fun <T> String.ext(): T = TODO()\n",
        &[("fun", Keyword), ("String", Type), ("ext", Function)],
    );
    assert_kinds(
        Language::Ruby,
        "def self.open(path)\nend\n",
        &[("def", Keyword), ("self", Receiver), ("open", Function)],
    );

    // 4. Kotlin / C# / Scala raw triple-quoted strings ignore `\` escapes and Kotlin supports `$` interp.
    let kt_raw = "val s = \"\"\"C:\\\"\"\"\nval x = 1\n";
    assert_span_invariants(Language::Kotlin, kt_raw);
    assert_kinds(
        Language::Kotlin,
        kt_raw,
        &[
            ("\"\"\"C:\\\"\"\"", String),
            ("val", Keyword),
            ("1", Number),
        ],
    );
    let kt_raw_interp = "val s = \"\"\"hi $name ${count + 1}\"\"\"\n";
    assert_span_invariants(Language::Kotlin, kt_raw_interp);
    assert_kinds(Language::Kotlin, kt_raw_interp, &[("1", Number)]);
}
