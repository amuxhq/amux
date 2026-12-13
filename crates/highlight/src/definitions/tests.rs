//! Each language's definitions query against a sample file of its own,
//! under `testdata/definitions/`: the whole list, with kinds, labels,
//! lines and nesting, and the chain at chosen lines, including one inside
//! a closure or lambda (which is no definition) and one outside any
//! definition.

use super::*;

/// The definitions as an indented outline, one per line: kind, label and
/// lines, indented by depth.
fn listed(definitions: &[Definition]) -> String {
    let mut out = String::new();
    for definition in definitions {
        let mut depth = 0;
        let mut parent = definition.parent;
        while let Some(at) = parent {
            depth += 1;
            parent = definitions[at].parent;
        }
        out.push_str(&format!(
            "{}{:?} {} {}-{}\n",
            "  ".repeat(depth),
            definition.kind,
            definition.label,
            definition.lines.start,
            definition.lines.end,
        ));
    }
    out
}

fn chain(definitions: &Definitions, line: u32) -> String {
    definitions
        .enclosing(LineRange::line(line))
        .iter()
        .map(|definition| definition.label.as_str())
        .collect::<Vec<_>>()
        .join(" › ")
}

#[track_caller]
fn check(language: Language, code: &str, expected: &str, chains: &[(u32, &str)]) {
    let definitions = Definitions::of(code, Some(language));
    assert_eq!(
        listed(definitions.all()),
        expected,
        "{language:?}'s definitions"
    );
    for (line, expected) in chains {
        assert_eq!(
            &chain(&definitions, *line),
            expected,
            "{language:?}: the chain at line {line}"
        );
    }
}

#[test]
fn rust() {
    check(
        Language::Rust,
        include_str!("../../testdata/definitions/sample.rs"),
        "\
Constant const MAX_BLOBS 5-6
Static static GREETING 8-8
Struct struct Store 10-14
Enum enum Error 16-19
Interface trait Backend 21-27
  Method fn read 22-22
  Method fn exists 24-26
Impl impl Store 29-45
  Constant const LIMIT 30-30
  Method fn open 32-36
  Method fn put 38-44
Impl impl Backend for &'a Store 47-51
  Method fn read 48-50
TypeAlias type Blobs 53-53
Macro macro_rules! blob 55-59
Module mod tests 61-69
  Function fn puts_a_blob 64-68
",
        &[
            (34, "impl Store › fn open"),
            (49, "impl Backend for &'a Store › fn read"),
            (66, "mod tests › fn puts_a_blob"),
            (11, "struct Store"),
            (30, "impl Store › const LIMIT"),
            (2, ""),
        ],
    );
    // `const _` names nothing: it is there for what it checks.
    check(
        Language::Rust,
        "const _: () = assert!(LIMIT > 0);\nconst LIMIT: usize = 4;\n",
        "\
Constant const LIMIT 2-2
",
        &[(1, "")],
    );
}

#[test]
fn python() {
    check(
        Language::Python,
        include_str!("../../testdata/definitions/sample.py"),
        "\
Constant MAX_BLOBS 5-5
Class class Error 9-10
Class class Store 13-36
  Constant LIMIT 16-16
  Method def __init__ 18-20
  Method def size 22-24
  Method def put 26-32
    Function def check 27-28
  Class class Entry 34-36
    Method def __repr__ 35-36
Function def open_store 39-42
Function def fetch 45-46
",
        &[
            (28, "class Store › def put › def check"),
            (22, "class Store › def size"),
            (36, "class Store › class Entry › def __repr__"),
            (41, "def open_store"),
            (7, ""),
        ],
    );
}

#[test]
fn go() {
    check(
        Language::Go,
        include_str!("../../testdata/definitions/sample.go"),
        "\
Constant const MaxBlobs 5-6
Constant const defaultName 9-9
Constant const limit 10-10
Static var ErrFull 13-13
Struct type Store 15-18
Interface type Backend 20-22
TypeAlias type Name 24-24
Function func Open 26-31
Method func (*Store).Put 33-39
Method func (Store).Read 41-44
",
        &[
            (36, "func (*Store).Put"),
            (17, "type Store"),
            (28, "func Open"),
            (9, "const defaultName"),
            (3, ""),
        ],
    );
    // A declaration of several names gives a definition for each, side by
    // side.
    check(
        Language::Go,
        "package p\n\nvar one, two int\n\nconst (\n\ta, b = 1, 2\n)\n",
        "\
Static var one 3-3
Static var two 3-3
Constant const a 5-7
Constant const b 5-7
",
        &[(3, "var one"), (6, "const a")],
    );
    // The blank identifier binds nothing, so it is no definition, beside
    // another name or alone.
    check(
        Language::Go,
        "package p\n\nvar matcher, _ = regexp.Compile(p)\n\nvar _ = check()\n\nfunc _() {}\n",
        "\
Static var matcher 3-3
",
        &[(5, "")],
    );
}

#[test]
fn swift() {
    check(
        Language::Swift,
        include_str!("../../testdata/definitions/sample.swift"),
        "\
Constant let maxBlobs 3-3
Class class Store 5-27
  Constructor init 10-12
  Method func put 14-18
  Struct struct Entry 20-26
    Method func describe 23-25
Enum enum StoreError 29-32
Interface protocol Backend 34-36
  Method func read 35-35
Impl extension Store: Backend 38-42
  Method func read 39-41
Class actor Cache 44-46
  Method func warm 45-45
TypeAlias typealias Blobs 48-48
Function func openStore 50-52
",
        &[
            (16, "class Store › func put"),
            (24, "class Store › struct Entry › func describe"),
            (40, "extension Store: Backend › func read"),
            (45, "actor Cache › func warm"),
            (1, ""),
        ],
    );
    // Every conformance, in the order the code lists them; and each name a
    // declaration of several gives.
    check(
        Language::Swift,
        "extension Store: First, Second, Third {\n    func a() {}\n}\nlet one = 1, two = 2\n",
        "\
Impl extension Store: First, Second, Third 1-3
  Method func a 2-2
Constant let one 4-4
Constant let two 4-4
",
        &[(2, "extension Store: First, Second, Third › func a")],
    );
}

#[test]
fn c() {
    check(
        Language::C,
        include_str!("../../testdata/definitions/sample.c"),
        "\
Constant max_name 6-6
Struct struct blob 8-12
Struct typedef struct store 14-17
Enum enum error 19-22
Union union value 24-27
Function full() 29-31
Function store_open() 33-38
Function store_put() 40-46
",
        &[
            (35, "store_open()"),
            (10, "struct blob"),
            (16, "typedef struct store"),
            (7, ""),
        ],
    );
    // Each constant of a declaration of several.
    check(
        Language::C,
        "const int low = 1, high = 2;\n",
        "\
Constant low 1-1
Constant high 1-1
",
        &[],
    );
}

#[test]
fn cpp() {
    check(
        Language::Cpp,
        include_str!("../../testdata/definitions/sample.cpp"),
        "\
Module namespace blobs 5-52
  Constant kMaxBlobs 7-7
  Enum enum Error 9-9
  Class class Store 11-28
    Constructor Store() 13-13
    Method ~Store() 14-14
    Method put() 16-16
    Method size() 18-20
    Struct struct Entry 22-24
  Function Store::put() 30-37
  Function largest() 39-46
  Module namespace detail 48-50
    Function reset() 49-49
",
        &[
            (33, "namespace blobs › Store::put()"),
            (19, "namespace blobs › class Store › size()"),
            (23, "namespace blobs › class Store › struct Entry"),
            (39, "namespace blobs › largest()"),
            (49, "namespace blobs › namespace detail › reset()"),
            (2, ""),
        ],
    );
    // A constructor defined outside its class is a constructor, under a
    // namespace or a template too; a destructor defined there is a
    // function, as any other method defined there is.
    check(
        Language::Cpp,
        "Store::Store(int size) {}\nStore::~Store() {}\nblobs::Store::Store() {}\ntemplate <class T>\nBox<T>::Box() {}\nStore::Other() {}\n",
        "\
Constructor Store::Store() 1-1
Function Store::~Store() 2-2
Constructor blobs::Store::Store() 3-3
Constructor Box<T>::Box() 4-5
Function Store::Other() 6-6
",
        &[(5, "Box<T>::Box()")],
    );
    // A function with a return type is no constructor, though its
    // namespace shares its name.
    check(
        Language::Cpp,
        "namespace n { int n(); }\nint n::n() { return 0; }\n",
        "\
Module namespace n 1-1
Function n::n() 2-2
",
        &[(2, "n::n()")],
    );
}

#[test]
fn java() {
    check(
        Language::Java,
        include_str!("../../testdata/definitions/sample.java"),
        "\
Class class Store 6-46
  Constant MAX_BLOBS 8-8
  Constructor Store() 12-13
  Method toString() 15-18
  Method put() 20-28
  Class class Entry 30-36
    Method describe() 33-35
  Enum enum Kind 38-45
    Method isLarge() 42-44
Interface interface Backend 48-50
  Method read() 49-49
Class record Blob 52-56
  Constructor Blob 53-55
",
        &[
            (22, "class Store › put()"),
            (43, "class Store › enum Kind › isLarge()"),
            (54, "record Blob › Blob"),
            (15, "class Store › toString()"),
            (3, ""),
        ],
    );
    // Each constant of a declaration of several.
    check(
        Language::Java,
        "class Limits {\n    static final int ONE=1, TWO=2;\n}\n",
        "\
Class class Limits 1-3
  Constant ONE 2-2
  Constant TWO 2-2
",
        &[(2, "class Limits › ONE")],
    );
}

#[test]
fn kotlin() {
    check(
        Language::Kotlin,
        include_str!("../../testdata/definitions/sample.kt"),
        "\
Constant const val MAX_BLOBS 5-5
Constant val defaultRoot 6-6
Static var opened 7-7
TypeAlias typealias Blobs 9-9
Class class Store 11-43
  Constructor init 16-18
  Constructor constructor 20-20
  Method fun read 22-23
  Method fun put 25-36
    Function fun fits 26-26
  Class companion object 38-42
    Constant const val LIMIT 39-39
    Method fun open 41-41
Interface interface Backend 45-47
  Method fun read 46-46
Interface interface Listener 49-51
  Method fun changed 50-50
Enum enum class Kind 53-58
  Method fun isLarge 57-57
Interface interface Outcome 60-64
  Class object Done 61-61
  Class class Failed 63-63
Class object Registry 66-68
  Method fun find 67-67
Constant val Kind.label 70-74
Function fun List<T>.second 76-76
Function fun openStore 78-80
",
        &[
            (26, "class Store › fun put › fun fits"),
            (29, "class Store › fun put"),
            (33, "class Store › fun put"),
            (41, "class Store › companion object › fun open"),
            (72, "val Kind.label"),
            (3, ""),
        ],
    );
    // A named companion goes by its name, and both accessors below a
    // property are its own.
    check(
        Language::Kotlin,
        "class Store {\n    companion object Factory {\n        fun String.open() {}\n    }\n}\nclass Other {\n    companion object : Opener {\n    }\n}\nvar Store.size: Int\n    get() = 1\n    set(value) {\n        resize(value)\n    }\n",
        "\
Class class Store 1-5
  Class companion object Factory 2-4
    Method fun String.open 3-3
Class class Other 6-9
  Class companion object 7-8
Static var Store.size 10-14
",
        &[(13, "var Store.size")],
    );
}

#[test]
fn javascript() {
    check(
        Language::JavaScript,
        include_str!("../../testdata/definitions/sample.js"),
        "\
Constant const MAX_BLOBS 3-3
Class class Store 7-31
  Constructor constructor 11-14
  Method put() 16-22
  Method onChange() 24-26
  Method get size 28-30
Function function openStore 33-38
  Function function helper 34-36
Function const load 40-43
Function function* names 45-47
",
        &[
            (17, "class Store › put()"),
            (35, "function openStore › function helper"),
            (41, "const load"),
            (25, "class Store › onChange()"),
            (5, ""),
        ],
    );
    // A class expression's methods are not a declared class's, so nothing
    // sits under the constant that holds it.
    check(
        Language::JavaScript,
        "const factory = () => class {\n    run() {}\n};\n",
        "\
Function const factory 1-3
",
        &[(2, "const factory")],
    );
}

#[test]
fn typescript() {
    check(
        Language::TypeScript,
        include_str!("../../testdata/definitions/sample.ts"),
        "\
Constant const MAX_BLOBS 3-3
Interface interface Backend 5-7
  Method read() 6-6
TypeAlias type Blobs 9-9
Enum enum Kind 11-14
Class class Store 16-35
  Constructor constructor 20-20
  Method read() 22-24
  Method put() 26-32
  Method onChange() 34-34
Class abstract class Base 37-39
  Method open() 38-38
Module namespace Stores 41-45
  Function function open 42-44
Function const load 47-49
",
        &[
            (27, "class Store › put()"),
            (43, "namespace Stores › function open"),
            (6, "interface Backend › read()"),
            (48, "const load"),
            (1, ""),
        ],
    );
    // A class expression's methods are not a declared class's, so nothing
    // sits under the constant or method that holds it.
    check(
        Language::TypeScript,
        "const factory = () => class {\n    run(): void {}\n};\nclass Outer {\n    make() {\n        return class { inner() {} };\n    }\n}\n",
        "\
Function const factory 1-3
Class class Outer 4-8
  Method make() 5-7
",
        &[(2, "const factory"), (6, "class Outer › make()")],
    );
}

#[test]
fn tsx() {
    check(
        Language::Tsx,
        include_str!("../../testdata/definitions/sample.tsx"),
        "\
Interface interface Props 3-5
Function function Greeting 7-15
Function const Badge 17-17
Class class Panel 19-23
  Method render() 20-22
",
        &[
            (9, "function Greeting"),
            (21, "class Panel › render()"),
            (17, "const Badge"),
            (2, ""),
        ],
    );
    check(
        Language::Tsx,
        "const factory = () => class {\n    run() { return <div />; }\n};\n",
        "\
Function const factory 1-3
",
        &[(2, "const factory")],
    );
}

#[test]
fn names_carry_what_tells_a_definition_apart() {
    let names = |language, code| -> Vec<String> {
        Definitions::of(code, Some(language))
            .all()
            .iter()
            .map(|definition| definition.name.clone())
            .collect()
    };
    let rust = names(
        Language::Rust,
        "impl<T: Clone> From<T>\n    for Store\n{\n}\n",
    );
    assert_eq!(rust, ["From<T> for Store"]);
    let go = names(
        Language::Go,
        include_str!("../../testdata/definitions/sample.go"),
    );
    assert!(go.contains(&"(*Store).Put".to_owned()), "{go:?}");
}

#[test]
fn a_range_sits_in_what_holds_all_of_it() {
    let definitions = Definitions::of(
        include_str!("../../testdata/definitions/sample.rs"),
        Some(Language::Rust),
    );
    let labels = |lines| -> Vec<&str> {
        definitions
            .enclosing(lines)
            .iter()
            .map(|definition| definition.label.as_str())
            .collect()
    };
    // From `fn open` into `fn put`: only the impl holds both.
    assert_eq!(labels(LineRange::new(34, 40)), ["impl Store"]);
    assert_eq!(labels(LineRange::new(40, 34)), ["impl Store"]);
    assert_eq!(labels(LineRange::new(39, 41)), ["impl Store", "fn put"]);
    assert!(labels(LineRange::new(44, 48)).is_empty());
}

#[test]
fn an_outline_holds_what_the_changes_touch_and_what_holds_that() {
    let definitions = Definitions::of(
        include_str!("../../testdata/definitions/sample.rs"),
        Some(Language::Rust),
    );
    let outline = definitions.outline(&[
        LineRange::new(33, 34),
        LineRange::line(49),
        LineRange::line(2),
    ]);
    assert_eq!(
        listed(&outline),
        "\
Impl impl Store 29-45
  Method fn open 32-36
Impl impl Backend for &'a Store 47-51
  Method fn read 48-50
"
    );
    assert_eq!(
        outline
            .iter()
            .map(|definition| definition.parent)
            .collect::<Vec<_>>(),
        [None, Some(0), None, Some(2)],
        "parents index into the outline itself"
    );
    assert!(definitions.outline(&[]).is_empty());
    assert!(definitions.outline(&[LineRange::line(2)]).is_empty());
}

#[test]
fn two_definitions_on_one_line_give_the_first() {
    let definitions = Definitions::of("impl A { fn one() {} fn two() {} }\n", Some(Language::Rust));
    assert_eq!(chain(&definitions, 1), "impl A › fn one");
    assert_eq!(definitions.all().len(), 3);
}

#[test]
fn a_comment_ending_a_line_of_code_is_not_the_next_definitions() {
    let definitions = Definitions::of(
        "const A: u8 = 1; // one\nfn two() {}\n",
        Some(Language::Rust),
    );
    assert_eq!(
        listed(definitions.all()),
        "Constant const A 1-1\nFunction fn two 2-2\n"
    );
    let spaced = Definitions::of("// About two.\n\nfn two() {}\n", Some(Language::Rust));
    assert_eq!(listed(spaced.all()), "Function fn two 3-3\n");
}

#[test]
fn a_language_without_definitions_has_none() {
    let code = "fn main() {}\nclass Foo:\n    pass\n";
    for language in [
        Language::Json,
        Language::Yaml,
        Language::Toml,
        Language::Html,
        Language::Css,
        Language::Markdown,
        Language::Xml,
        Language::Dockerfile,
        Language::Ini,
        Language::Diff,
    ] {
        assert!(!Definitions::supported(language), "{language:?}");
        let definitions = Definitions::of(code, Some(language));
        assert!(definitions.is_empty(), "{language:?}");
        assert!(definitions.enclosing(LineRange::line(1)).is_empty());
        assert!(definitions.outline(&[LineRange::new(1, 3)]).is_empty());
    }
    assert!(Definitions::of(code, None).is_empty());
}

#[test]
fn every_language_reports_expected_definitions_support() {
    for language in Language::ALL {
        let expected = !matches!(
            language,
            Language::Json
                | Language::Yaml
                | Language::Toml
                | Language::Html
                | Language::Css
                | Language::Markdown
                | Language::Xml
                | Language::Dockerfile
                | Language::Ini
                | Language::Diff
        );
        assert_eq!(Definitions::supported(language), expected, "{language:?}");
    }
}

#[test]
fn new_code_and_schema_languages_extract_definitions() {
    // SQL
    check(
        Language::Sql,
        "-- Users table.\nCREATE TABLE users (\n  id INT PRIMARY KEY\n);\nCREATE OR REPLACE FUNCTION get_user(uid INT) RETURNS TEXT AS $$\n  SELECT 'ok';\n$$ LANGUAGE sql;\n",
        "\
Struct table users 1-4
Function function get_user 5-7
",
        &[(3, "table users"), (6, "function get_user")],
    );

    // Ruby
    check(
        Language::Ruby,
        "module Storage\n  MAX_SIZE = 1024\n  class Store\n    def initialize(path)\n      @path = path\n    end\n    def read(name)\n      name\n    end\n  end\nend\n",
        "\
Module module Storage 1-11
  Constant MAX_SIZE 2-2
  Class class Store 3-10
    Constructor def initialize 4-6
    Method def read 7-9
",
        &[(8, "module Storage › class Store › def read")],
    );

    // Protobuf
    check(
        Language::Protobuf,
        "syntax = \"proto3\";\nmessage Blob {\n  oneof payload {\n    bytes raw = 1;\n  }\n}\nenum Kind {\n  SMALL = 0;\n}\nservice Store {\n  rpc Put(Blob) returns (Blob);\n}\n",
        "\
Struct message Blob 2-6
  Union oneof payload 3-5
Enum enum Kind 7-9
Interface service Store 10-12
  Method rpc Put 11-11
",
        &[
            (4, "message Blob › oneof payload"),
            (11, "service Store › rpc Put"),
        ],
    );

    // Zig
    check(
        Language::Zig,
        "const MAX = 10;\nconst Store = struct {\n    pub fn open() void {\n    }\n};\npub fn main() void {}\ntest \"basic\" {\n}\n",
        "\
Constant const MAX 1-1
Struct struct Store 2-5
  Method fn open 3-4
Function fn main 6-6
Function test \"basic\" 7-8
",
        &[(3, "struct Store › fn open")],
    );

    // C#
    check(
        Language::CSharp,
        "namespace Amux {\n    public class Store {\n        public const int Limit = 10;\n        public Store() {}\n        public void Open() {\n        }\n    }\n}\n",
        "\
Module namespace Amux 1-8
  Class class Store 2-7
    Constant Limit 3-3
    Constructor Store() 4-4
    Method Open() 5-6
",
        &[(5, "namespace Amux › class Store › Open()")],
    );

    // PHP
    check(
        Language::Php,
        "<?php\nclass Store {\n    const LIMIT = 4;\n    public function __construct() {}\n    public function open() {\n    }\n}\nfunction helper() {}\n",
        "\
Class class Store 2-7
  Constant const LIMIT 3-3
  Constructor function __construct 4-4
  Method function open 5-6
Function function helper 8-8
",
        &[(5, "class Store › function open")],
    );

    // Lua
    check(
        Language::Lua,
        "local function helper(x)\n  return x\nend\nfunction Store:open()\n  return 1\nend\n",
        "\
Function function helper 1-3
Method function Store:open 4-6
",
        &[(5, "function Store:open")],
    );

    // Elixir
    check(
        Language::Elixir,
        "defmodule Store do\n  def open(path) do\n    path\n  end\n  defp check(x), do: x\nend\n",
        "\
Module defmodule Store 1-6
  Method def open 2-4
  Method defp check 5-5
",
        &[(3, "defmodule Store › def open")],
    );

    // Scala
    check(
        Language::Scala,
        "object Store {\n  def open(): Unit = {\n  }\n}\ncase class Blob(name: String)\n",
        "\
Class object Store 1-4
  Method def open 2-3
Class class Blob 5-5
",
        &[(2, "object Store › def open")],
    );

    // GraphQL
    check(
        Language::GraphQL,
        "scalar Date\ntype User {\n  id: ID!\n}\nquery GetUser {\n  user { id }\n}\n",
        "\
TypeAlias scalar Date 1-1
Struct type User 2-4
Function query GetUser 5-7
",
        &[(3, "type User"), (6, "query GetUser")],
    );

    // HCL
    check(
        Language::Hcl,
        "variable \"region\" {\n  default = \"us-east-1\"\n}\nresource \"aws_s3_bucket\" \"blobs\" {\n  bucket = \"amux\"\n}\n",
        "\
Static variable region 1-3
Struct resource aws_s3_bucket.blobs 4-6
",
        &[(5, "resource aws_s3_bucket.blobs")],
    );

    // Nix
    check(
        Language::Nix,
        "{\n  mkStore = { path }: path;\n  version = \"1.0\";\n}\n",
        "\
Function mkStore 2-2
Constant version 3-3
",
        &[(2, "mkStore")],
    );

    // Shell
    check(
        Language::Shell,
        "readonly MAX_TRIES=3\nfunction setup() {\n  echo ok\n}\ncleanup() {\n  rm -rf tmp\n}\n",
        "\
Constant readonly MAX_TRIES 1-1
Function function setup 2-4
Function cleanup() 5-7
",
        &[(3, "function setup"), (6, "cleanup()")],
    );

    // Makefile
    check(
        Language::Makefile,
        "CC := clang\n# Compile\nbuild: main.c\n\t$(CC) main.c\n",
        "\
Constant CC 1-1
Function build: 2-4
",
        &[(4, "build:")],
    );
}

#[test]
fn kinds_keep_their_numbers() {
    use DefinitionKind::*;
    let numbered = [
        (Module, 1),
        (Class, 2),
        (Struct, 3),
        (Enum, 4),
        (Union, 5),
        (Interface, 6),
        (Impl, 7),
        (TypeAlias, 8),
        (Function, 9),
        (Method, 10),
        (Constructor, 11),
        (Constant, 12),
        (Static, 13),
        (Macro, 14),
    ];
    for (kind, number) in numbered {
        assert_eq!(kind as u32, number, "{kind:?}");
    }
}

#[test]
fn review_regressions_definitions() {
    // 1. Trailing `typedef` at EOF in C must not panic.
    check(Language::C, "typedef", "", &[]);

    // 2. Rust `impl` with `Fn() -> i32` in generic bounds must not mismatch `<` / `>`.
    check(
        Language::Rust,
        "impl<F: Fn() -> i32> Runner for F {\n    fn run(&self) -> i32 {\n        self()\n    }\n}\n",
        "\
Impl impl Runner for F 1-5
  Method fn run 2-4
",
        &[(3, "impl Runner for F › fn run")],
    );

    // 3. Kotlin multiline `fun` and multiline primary-constructor `class`.
    check(
        Language::Kotlin,
        "class Store(\n    val path: String,\n) : Backend {\n    fun write(\n        key: String,\n        value: ByteArray,\n    ) {\n        save(key, value)\n    }\n}\n",
        "\
Class class Store 1-10
  Method fun write 4-9
",
        &[(8, "class Store › fun write")],
    );

    // 4. Scala multiline `def` with type params and curried param lists.
    check(
        Language::Scala,
        "class Store(\n  path: String\n) {\n  def write[T](\n    key: String\n  )(value: T): Unit = {\n    save(key, value)\n  }\n}\n",
        "\
Class class Store 1-9
  Method def write 4-8
",
        &[(7, "class Store › def write")],
    );

    // 5. Python multiline signature and column-0 continuation inside triple-quoted string.
    check(
        Language::Python,
        "class Store:\n    def write(\n        self,\n        key: str,\n    ) -> None:\n        \"\"\"Docstring\ncolumn zero line\n\"\"\"\n        return None\n\ndef top() -> int:\n    return 1\n",
        "\
Class class Store 1-9
  Method def write 2-9
Function def top 11-12
",
        &[(9, "class Store › def write"), (12, "def top")],
    );

    // 6. Semicolon-free JavaScript / TypeScript `const`, `type`, and class fields.
    check(
        Language::TypeScript,
        "type Id = string\ntype Mode =\n  | \"read\"\n  | \"write\"\nconst LIMIT = 10\nconst greet = (name: string) => {\n  return name\n}\nclass Store {\n  count = 0\n  open() {\n    return this.count\n  }\n}\n",
        "\
TypeAlias type Id 1-1
TypeAlias type Mode 2-4
Constant const LIMIT 5-5
Function const greet 6-8
Class class Store 9-14
  Method open() 11-13
",
        &[(7, "const greet"), (12, "class Store › open()")],
    );
}
