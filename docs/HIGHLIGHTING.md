# Syntax highlighting

*For developers changing how amux colours code: chat code blocks, edit cards, file views and the review page's diffs, on every client.*

One pure-Rust, zero-dependency engine colours every piece of code amux shows:
the [`highlight`](../crates/highlight/src/lib.rs) crate. Code and its language
go in; byte-range token spans come out, each span tagged with a
[`TokenKind`](#kinds-and-colours). A client maps each kind to a colour of its
own palette, so the same block has the same runs on the terminal, the Mac, the
iPhone and Android and reads in each one's colours.

The same token stream also drives a file's **definitions**: its modules, types,
functions and item-level values, from which the review page says where a hunk
sits (`impl Store › fn open`) and which definitions a change touches.

Two callers use it in different ways:

- **Clients** colour the code a chat or file view shows: fenced blocks in an
  agent's markdown, the hunks an edit card shows, and opened source files. The
  terminal calls `ui_code` directly and the Mac, iPhone, Android apps, and Mac
  storybook call the same pure functions through `app-values` (no runtime
  required).
- **The agent's host** colours a review's diffs from whole files via
  `highlight::analyze`, because a hunk coloured alone is wrong whenever it
  starts inside a block comment or a string ([reviews](REVIEWS.md#file-bodies)).

## Languages

35 languages are supported explicitly; unrecognised fences and files stay plain.

| Family | Languages | Scanner | Definitions |
| --- | --- | --- | --- |
| Systems & compiled | Rust, Swift, Go, C, C++, Zig | `lex/code.rs` | Yes |
| Web & JVM | TypeScript, TSX, JavaScript, Java, Kotlin, C#, Scala | `lex/code.rs` | Yes |
| Scripting & functional | Python, Ruby, PHP, Lua, Elixir, Nix | `lex/code.rs` | Yes |
| Schemas & infrastructure | SQL, Protobuf, GraphQL, HCL/Terraform | `lex/code.rs` | Yes |
| Shell & build | Shell (bash/sh/zsh), Makefile | `lex/shell.rs` | Yes |
| Containers | Dockerfile | `lex/shell.rs` | No |
| Data & config | JSON/JSONC/JSON5, YAML, TOML, INI/`.env` | `lex/data.rs` | No |
| Markup & prose | HTML (with embedded `<script>` JS and `<style>` CSS), XML/SVG, CSS/SCSS/Less, Markdown | `lex/markup.rs` | No |
| Diffs | Unified diff (`+`/`-`, counted hunks, `---`/`+++` headers) | `lex/mod.rs` | No |

**Picking a language** is a table lookup, never a guess
([`language.rs`](../crates/highlight/src/language.rs)):

1. A fence's info string: its first word, in any case, through an alias table
   of the words agents write (`zsh`, `sh` and `console` are shell, `jsonc` is
   JSON, `mjs` is JavaScript, `h` is C, `postgres` is SQL, `tf` is HCL,
   `patch` is a diff).
2. A file: files known by name (`.zshrc`, `Cargo.lock`, `Makefile`,
   `Dockerfile`, `Dockerfile.*`, `Rakefile`, `Gemfile`, `.env`, `.env.*`), else
   its extension, else for a file with neither the interpreter its `#!` line
   names, read through `env` and without a version suffix (`python3.12` is
   Python). The edit card reads the `#!` from the first line of the change.
3. Nothing else — unknown fences and files draw plain so logs, transcripts and
   diagrams are never mis-coloured.

`Language::name` is the language's canonical lowercase word, which
`Language::from_fence` reads back. It is what `GetChanges` reports as a changed
file's `language` ([changes](WIRE.md#changes)).

## Kinds and colours

Every word and mark of code has a kind. `Plain` is left for spaces, prose and
text that is not code. The colours follow One Dark Pro's assignment of hues,
and One Light's in light:

| Kind | What it is | Colour |
| --- | --- | --- |
| `Keyword` | The language's own words | Purple |
| `String`, `Comment` | | Green, grey |
| `Escape` | `\n` in a string, and the marks of an interpolation: `${` `}` | Cyan |
| `Number`, `Constant` | `42`; `true`, `nil`, `:ok`, `MAX_LEN` | Orange |
| `Parameter` | A parameter where it is declared, an argument's name at a call, a command's flag | Orange |
| `Attribute` | `#[derive]`, `@State`, a markup tag's attribute, a CSS class | Orange |
| `Type`, `Module`, `Receiver` | `Vec`; `std::io`; `self`, `this` | Yellow |
| `Function` | Where it is defined and where it is called | Blue |
| `Property`, `Tag` | A field, and a key of JSON, YAML, TOML or CSS; a markup element | Red |
| `Variable` | Any other name | The reading ink |
| `Operator` | | Cyan |
| `Punctuation` | Brackets and `,` `;` `:` `.` | A quieter grey |
| `Inserted`, `Deleted` | Lines of a block written as a diff | A change's green and red |

Kinds are finer than any one palette needs, so a palette that tells, say,
parameters from constants is a change to the palette alone.

**Names are told apart by where they stand**
([`lex/names.rs`](../crates/highlight/src/lex/names.rs)), from a table of rules
for each language and the line at hand: what precedes the name, what follows
it, and how it is spelled. Two things are known beyond the line, because both
commonly run over several: that it is inside a function's signature, and that it
is inside an attribute or an import. It is a lexer and not a parser, so it
guesses where only a parser could know: a parameter is told only where it is
declared, a Python field from its place on the line, an enum's variant from its
capital.

## Architecture & API

Highlighting is **stateless, synchronous, and line-stateful**:

- **Zero startup cost:** No C grammars, no query compilation, no background
  compiler threads, and no `settled` placeholder frames. The first call on any
  language returns final spans immediately.
- **Copyable `LineState(u64)`:** Every cross-line construct (nested block
  comments in Rust/Swift/Kotlin/Scala, raw/triple/template/dollar-quoted
  strings, HTML `<script>`/`<style>` blocks, Markdown fences, YAML block
  scalars, Shell/HCL heredocs, Ruby `=begin`..`=end`, Dockerfile continuations,
  signatures, attributes, JSX tags and their text, counted diff hunks) packs
  into a single 64-bit `Copy` state.
- **Few spans:** the space after a token joins its span, and neighbours of one
  kind share one, so `pub async fn ` is a single span.
- **Bounded work:** code within strings within code is lexed eight deep and is
  plain below that, so no file can exhaust the stack, and a line is never
  rescanned for each of its tokens.
- **Primitives in [`crates/highlight/src/lib.rs`](../crates/highlight/src/lib.rs):**
  - `highlight_line(line, lang, state, out) -> LineState` — highlights one line
    into a reused `Vec<TokenSpan>` (foundation for O(new lines) streaming,
    per-side patch highlighting, and read-only file explorer viewports).
  - `highlight_with(code, lang, on_line)` — streams every line and its
    `&[TokenSpan]` through a callback with zero per-token `String` allocations.
  - `highlight(code, lang) -> HighlightedLines` — flat two-allocation storage
    (`Vec<TokenSpan>` + `Vec<u32>` line offsets).
  - `analyze(code, lang) -> Analysis` — single-pass highlighting +
    `Definitions`, reusing the highlighted spans so comments and strings are
    never scanned twice.

## Definitions

[`crates/highlight/src/definitions/`](../crates/highlight/src/definitions/)
extracts definitions directly from `(code, &HighlightedLines)` across all 25
code and schema languages (data and markup languages report
`Definitions::supported == false`):

- **A definition** has a kind, a name, a label, its lines (1-based, both ends
  included) and its parent. `DefinitionKind` discriminants (`1..=14`) are fixed
  protocol numbers matching `ReviewDefinitionKind`.
- **A label is a name, never a signature**, in the language's own word
  (`fn open`, `def put`, `func (*Store).Put`, `impl Display for Store`,
  `extension Store: Backend`, `put()` where a language has no word).
- **Extent:** Leading standalone doc comments, attributes/decorators
  (`#[...]`, `@...`, `template <...>`) directly above a definition attach to
  it; single-spec Go `const (...)` blocks grow to their wrapper; Kotlin
  properties extend over trailing `get()`/`set(...)` accessors.
- **What counts:** Named modules, types, functions, methods, constructors, and
  item-level constants/statics/macros. Closures, lambdas, anonymous class/object
  members, and blank `_` bindings are excluded.

## Where it runs

- **The formatting layer (`crates/ui-code`, `crates/ui-format` & `crates/app-values`):**
  Pure synchronous `highlight_block(code, info)`, `highlight_patch(path, hunks)`,
  and `highlight_file(path, text)` pack directly from `highlight_with` /
  `highlight_line` into `ui_format::HighlightedCode` (packed `(start, end, tag)`
  `u32` triples + 31-bit FNV-1a line hashes) with zero per-token `String`
  allocations. Each hunk of a patch is coloured independently, and old/new
  sides within a hunk are lexed separately with `highlight_line`. The UniFFI
  exports live in [`crates/app-values/src/code.rs`](../crates/app-values/src/code.rs)
  rather than `app-bridge` because colouring needs no runtime, so the Mac
  storybook — which links only `app-values` — colours code identically to the
  apps ([iPhone](IOS.md), [Mac](MAC.md)).
- **The terminal (`crates/tui/src/code.rs`):** Calls `ui_code` synchronously
  with no unsettled redraw scheduling; maps each `TokenKind` to the theme's
  syntax palette (and over diff tints on edit cards).
- **Apple (`CodeHighlighting.swift`) & Android (`CodeHighlighting.kt`):**
  On Apple every screen is handed `CodeHighlighting.shared` unless a test
  hands it another; both
  platforms fetch once off the main thread (or hit the in-memory request
  cache), keep block/patch results by content, and draw. No 50 ms `settled`
  retry polling.
- **The agent's host (`crates/node/src/reviews/files.rs`):** Runs
  `highlight::analyze` once per uncached blob, caches flat `Body::Code`
  (`Box<[ReviewRun]>` + `Box<[u32]>` line starts + `Definitions`) by object id
  in a 64 MiB LRU cache, and streams `GetFiles` chunks in requested file order.

## Measured sizes and timings

Measured on macOS (`Mac14,6`) comparing the pure-Rust engine (35 languages, 25
with definitions) against the previous tree-sitter build (19 C grammars, 11
with definitions):

| Benchmark | Metric | Previous (tree-sitter) | Current (pure Rust) |
| --- | --- | ---: | ---: |
| `//crates/amux:amux-macos-release` | Stripped (`strip -x`) / Gzip (`-9`) | 64.7 MiB / 20.6 MiB | **42.9 MiB / 18.3 MiB** (**−21.7 MiB stripped**) |
| `review_files::measure_large_review_pipeline` (120 files, 16,320 changed lines) | `GetFiles` first chunk / all 115 files (cold) | 154.8 ms / 503.5 ms | **26.4 ms / 266.6 ms** (**5.9×** faster first chunk) |
| `review_files::what_highlighting_costs_the_host` | 50 × 400-line Rust files / all 17 sample languages | 43.8 ms / 226.5 ms | **27.4 ms / 24.2 ms** (**9.4×** faster across languages) |
| `review_files::what_highlighting_costs_the_host` | Resident memory after all grammars | 76.5 MiB (+21.3 MiB) | **26.9 MiB (+2.0 MiB)** |
| `just bench-bridge` (200-line Rust block) | Cold highlight + JSON round-trip | 8.10 ms | **204 µs** (**39.7×** faster, zero polling) |

Telling names, operators and punctuation apart came later, and cost little:
the lexers read this repository at about 185 MB/s, as they had before, the host
measurements above did not slow down, and the same large review went from
1.40 MiB to 1.52 MiB on the wire. Drawing it on the iPhone simulator went from
5.0 ms to 5.8 ms of main-thread work a scroll step.

## Decisions and rejected alternatives

- **Replacing tree-sitter with pure-Rust line-stateful lexers.** Tree-sitter
  plus 19 C grammars added ~17–24 MiB to stripped shipping binaries, required
  per-grammar query compilation on first use (up to 400 ms for Swift), forced
  `settled` polling loops across every client, and parsed review files twice
  (once for highlighting, once for definitions). Pure-Rust line-stateful lexers
  eliminate all C dependencies, drop startup cost to zero, and expand coverage
  from 19 to 35 languages (including SQL, Ruby, Protobuf, Zig, C#, PHP, Lua,
  Elixir, Scala, GraphQL, HCL, Nix, Makefile, XML, Dockerfile, INI).
- **A local name stays in the reading ink.** One Dark Pro draws locals and
  fields in one red. Drawn that way on real code, red took over, locals and
  fields could not be told apart, and a removed line was red on red. With
  locals in the ink, a field stands out from the name it is read from
  (`row.state`), and a diff still reads as added and removed.
- **A parameter is not followed into the body.** An editor with a language
  server colours each later use as a parameter too. That needs scopes, which a
  line-stateful lexer does not have.
- **No generic fallback lexer.** Guessing syntax on unlabelled fences in agent
  chats mis-colours logs, transcripts, and ASCII diagrams; unknown languages
  stay plain.
- **Keeping `ReviewRun` on the `GetFiles` wire protocol** instead of sending
  `LineState` to clients, avoiding host/client lexer version coupling.
- **Keeping syntect.** Syntect would still require a separate definitions
  engine and ships TextMate regex grammars with larger data tables and no
  shared definition extraction.

## Tests

| What | Where | Run |
| --- | --- | --- |
| Snippet highlighting for all 35 languages, names told apart by place, diff prefixes, `highlight_line` streaming equivalence, and `analyze` | [`crates/highlight/src/tests.rs`](../crates/highlight/src/tests.rs) | `just test-crate highlight` |
| Fence words, extensions, names and `#!` lines | [`crates/highlight/src/language.rs`](../crates/highlight/src/language.rs) | `just test-crate highlight` |
| Definitions goldens (11 sample files) + all 14 new code/schema languages | [`crates/highlight/src/definitions/tests.rs`](../crates/highlight/src/definitions/tests.rs) | `just test-crate highlight` |
| Block, patch (per-side & per-hunk), and file packing | [`crates/ui-code/src/lib.rs`](../crates/ui-code/src/lib.rs) | `just test-crate ui-code` |
| `HighlightedCode` JSON shape and span expansion | [`crates/ui-format/src/code.rs`](../crates/ui-format/src/code.rs) | `just test-crate ui-format` |
| TUI markdown rendering, diff tints, and palette contrast | `crates/tui/src/` | `just test-tui` |
| Bridge highlighting and values round-trips | [`crates/app-values/src/code.rs`](../crates/app-values/src/code.rs) | `just test-crate app-values` |
| Swift `CodeHighlightingTests`, `NativeTextTests`, `FilePaneTests` | `apps/apple/` | `just mac test`, `just ios unit` |
| Kotlin `CodeHighlightingTest`, `FileScreenTest` | `apps/android/` | Android unit tests |
| Host review highlighting, definitions, caching, and streaming | [`crates/node/tests/review_files.rs`](../crates/node/tests/review_files.rs) | `just test-crate node` |
