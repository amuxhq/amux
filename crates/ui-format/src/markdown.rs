//! Agent text as markdown, parsed once for every client. A reply, a plan
//! and a prompt reach each client as [`Markdown`]: the source and the
//! blocks it parses to, so every client draws the same structure from the
//! same reading and none of them parses on its own thread at draw time.
//!
//! The reading is CommonMark with GitHub's tables, task lists,
//! strikethrough and bare web addresses as links, with one change for
//! what an agent or a person writes: a single newline stays a line break.
//! Agents write lists, logs and "one per line" answers as lines, and
//! Claude's and Codex's own interfaces draw them so; a blank line still
//! parts paragraphs. A markdown file is read as CommonMark reads it, a
//! single newline being a space: files are wrapped at a column for their
//! source, and kept as lines they would break a page's paragraphs into a
//! staircase.
//!
//! A line break, either way, stays inside its paragraph: it is a `\n` in a
//! run's text, never the end of a block. A client draws it as a new line
//! with the paragraph's own line spacing, not the space between blocks.
//!
//! Rows are built again whenever their item changes, and the terminal
//! builds the rows it draws on every frame, so a parse is kept by its
//! source and shared: a reply is parsed once for each revision of its
//! text, and drawing it again copies no blocks.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex};

use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

use crate::{FileLink, file_path};

/// Text as written, and the blocks it reads as.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Markdown {
    /// The text as the agent or person wrote it, for copying and for
    /// reading aloud.
    pub source: String,
    // Shared with the parse kept for this source, so a row built again
    // copies no blocks.
    pub blocks: Arc<Vec<ProseBlock>>,
}

/// UniFFI record projection of [`Markdown`] with plain `Vec<ProseBlock>`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MarkdownView {
    pub source: String,
    pub blocks: Vec<ProseBlock>,
}

uniffi::custom_type!(Markdown, MarkdownView, {
    lower: |md| MarkdownView {
        source: md.source,
        blocks: (*md.blocks).clone(),
    },
    try_lift: |view| Ok(Markdown {
        source: view.source,
        blocks: Arc::new(view.blocks),
    }),
});

/// One block of prose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum ProseBlock {
    /// Level 1 to 6.
    Heading {
        level: u32,
        text: Vec<InlineRun>,
    },
    Paragraph {
        text: Vec<InlineRun>,
    },
    /// Numbered from `start` when `ordered`, else bulleted. `depth` is how
    /// many lists hold this one: 0 for a list of its own. A client sizes
    /// the marker column for the list's widest marker, so every item's
    /// text starts at one edge. A `tight` list was written without blank
    /// lines between its items, and its items sit close; a loose one's are
    /// parted as paragraphs are.
    List {
        ordered: bool,
        start: u64,
        depth: u32,
        tight: bool,
        items: Vec<ProseItem>,
    },
    Quote {
        blocks: Vec<ProseBlock>,
    },
    /// Each row holds a cell per column, as the header does; `alignments`
    /// has one entry per column.
    Table {
        alignments: Vec<TableAlign>,
        header: Vec<Vec<InlineRun>>,
        rows: Vec<Vec<Vec<InlineRun>>>,
    },
    Rule,
    /// Code, with the first word of its fence's info string as its
    /// language (empty when it names none, and for indented code). Its
    /// lines are parted by `\n`. `closed` is false for a fence the text
    /// ends inside: in a reply still streaming, the block still being
    /// written. That one keeps a last empty line after a final newline,
    /// which says the line before it is complete.
    Code {
        language: String,
        code: String,
        closed: bool,
    },
}

/// One list item: its blocks, the first drawn beside the marker; and for
/// a task list's item, whether its task is done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ProseItem {
    #[uniffi(default = None)]
    pub task: Option<bool>,
    pub blocks: Vec<ProseBlock>,
}

/// How a table column's cells sit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum TableAlign {
    /// As the column's text runs: the markdown named no alignment.
    None,
    Left,
    Center,
    Right,
}

/// A stretch of inline text that is all one style. A line break is a
/// `\n` in its text. Neighbouring runs differ in style.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct InlineRun {
    pub text: String,
    pub strong: bool,
    pub emphasis: bool,
    pub strikethrough: bool,
    /// Inline code.
    pub code: bool,
    /// The address the run links to, as written. Whether a client opens
    /// it is the client's to decide.
    #[uniffi(default = None)]
    pub link: Option<String>,
    /// The file the run opens: one it links to, or one named in inline
    /// code. Never beside `link`.
    #[uniffi(default = None)]
    pub file: Option<FileLink>,
}

/// Its text, after its styles when it has any (`strong code "x"`), so a
/// view's debug form, which the goldens record, stays readable.
impl std::fmt::Debug for InlineRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (on, name) in [
            (self.strong, "strong"),
            (self.emphasis, "emphasis"),
            (self.strikethrough, "strikethrough"),
            (self.code, "code"),
        ] {
            if on {
                write!(f, "{name} ")?;
            }
        }
        if let Some(link) = &self.link {
            write!(f, "link({link:?}) ")?;
        }
        if let Some(file) = &self.file {
            write!(f, "file({:?}", file.path)?;
            for line in [file.line, file.last_line].into_iter().flatten() {
                write!(f, ":{line}")?;
            }
            write!(f, ") ")?;
        }
        self.text.fmt(f)
    }
}

impl InlineRun {
    /// `text` in no style at all.
    pub fn plain(text: impl Into<String>) -> InlineRun {
        InlineRun {
            text: text.into(),
            ..InlineRun::default()
        }
    }

    fn same_style(&self, other: &InlineRun) -> bool {
        self.strong == other.strong
            && self.emphasis == other.emphasis
            && self.strikethrough == other.strikethrough
            && self.code == other.code
            && self.link == other.link
            && self.file == other.file
    }
}

/// The source alone: a row's debug form, which the views' goldens record,
/// reads as its words, and the blocks are the parser's, tested here.
impl std::fmt::Debug for Markdown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.source.fmt(f)
    }
}

impl Markdown {
    /// `source` parsed. `streaming` is for text still being written: a
    /// last line that could still become a table's header waits until the
    /// line under it says whether it does, so a table does not first
    /// appear as a paragraph of pipes, and marks not closed yet are drawn
    /// as what they are becoming.
    pub fn parse(source: &str, streaming: bool) -> Markdown {
        Markdown {
            source: source.to_owned(),
            blocks: kept(source, streaming),
        }
    }

    /// The text of the file at `path` on an agent's host. A link in it is
    /// from the file's own folder, as it is wherever the file is read; a
    /// path named in inline code is from the agent's, as one in a reply is.
    /// Not kept, as a reply's parse is: the page holds it while it is open.
    pub fn of_file(source: &str, path: &str) -> Markdown {
        let folder = path.rfind(['/', '\\']).map_or("", |at| &path[..=at]);
        Markdown {
            source: source.to_owned(),
            blocks: Arc::new(parse(&normalized(source), Some(folder))),
        }
    }

    /// The text of every block, without its markup, one block to a line.
    pub fn plain_text(&self) -> String {
        let mut out = Vec::new();
        for block in self.blocks.iter() {
            block_text(block, &mut out);
        }
        out.join("\n")
    }
}

/// A one-line label an agent wrote, such as a question or an option, read
/// for its inline markdown alone: `1. Rust` and `# 42` stay as written
/// rather than becoming a list or a heading.
pub fn inline_runs(source: &str) -> Vec<InlineRun> {
    if source.is_empty() {
        return Vec::new();
    }
    let escaped: Vec<String> = normalized(source)
        .split('\n')
        .map(escape_block_start)
        .collect();
    let mut runs = Vec::new();
    for block in parse(&escaped.join("\n"), None) {
        if let ProseBlock::Paragraph { text } = block {
            if !runs.is_empty() {
                runs.push(InlineRun::plain("\n"));
            }
            runs.extend(text);
        }
    }
    // Whatever else the label could have read as, its words are never
    // lost.
    if runs.is_empty() && !source.trim().is_empty() {
        return vec![InlineRun::plain(source)];
    }
    coalesce(runs)
}

/// The text of inline runs, without their markup.
pub fn runs_text(runs: &[InlineRun]) -> String {
    runs.iter().map(|run| run.text.as_str()).collect()
}

fn block_text(block: &ProseBlock, out: &mut Vec<String>) {
    match block {
        ProseBlock::Heading { text, .. } | ProseBlock::Paragraph { text } => {
            out.push(runs_text(text));
        }
        ProseBlock::List { items, .. } => {
            for item in items {
                for block in &item.blocks {
                    block_text(block, out);
                }
            }
        }
        ProseBlock::Quote { blocks } => {
            for block in blocks {
                block_text(block, out);
            }
        }
        ProseBlock::Table { header, rows, .. } => {
            for row in std::iter::once(header).chain(rows) {
                out.push(
                    row.iter()
                        .map(|cell| runs_text(cell))
                        .collect::<Vec<_>>()
                        .join("\t"),
                );
            }
        }
        ProseBlock::Rule => {}
        ProseBlock::Code { code, .. } => out.push(code.clone()),
    }
}

/// A line's first character escaped when it would open a block, so the
/// line can only be a paragraph's.
fn escape_block_start(line: &str) -> String {
    let line = line.trim_start_matches([' ', '\t']);
    let Some(first) = line.chars().next() else {
        return String::new();
    };
    let after = line[first.len_utf8()..].chars().next();
    let opens = match first {
        // A heading, a quote, a setext underline or a table: escaping
        // these changes no inline reading.
        '#' | '>' | '=' | '|' => true,
        // A bullet, or a rule; `**strong**` and `_em_` are neither.
        '-' | '+' | '*' | '_' => {
            matches!(after, None | Some(' ' | '\t'))
                || line.chars().all(|c| c == first || c == ' ' || c == '\t')
        }
        // A fence; a code span opens with fewer.
        '`' | '~' => line.starts_with(&first.to_string().repeat(3)),
        _ => false,
    } || is_delimiter_prefix(line);
    if opens {
        return format!("\\{line}");
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && matches!(line[digits..].chars().next(), Some('.' | ')')) {
        return format!("{}\\{}", &line[..digits], &line[digits..]);
    }
    line.to_owned()
}

/// Parses kept by source. Finished text is kept in two generations, so a
/// source read within the last few hundred parses is found again and the
/// oldest go a generation at a time. Text still streaming is kept apart
/// and only its latest few revisions: a long reply arriving in a thousand
/// pieces is a thousand sources, each read once or, by the terminal, for
/// the frames until the next piece, and keeping them all would hold the
/// reply many times over and push finished parses out.
struct Kept {
    now: HashMap<String, Arc<Vec<ProseBlock>>>,
    before: HashMap<String, Arc<Vec<ProseBlock>>>,
    /// The latest streaming revisions, newest last.
    streaming: VecDeque<(String, Arc<Vec<ProseBlock>>)>,
}

const KEPT_PER_GENERATION: usize = 512;

/// Enough for every reply streaming at once in the chats a client shows.
const KEPT_STREAMING: usize = 8;

static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(|| {
    Mutex::new(Kept {
        now: HashMap::new(),
        before: HashMap::new(),
        streaming: VecDeque::new(),
    })
});

fn kept(source: &str, streaming: bool) -> Arc<Vec<ProseBlock>> {
    {
        let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if streaming {
            if let Some((_, blocks)) = kept.streaming.iter().find(|(kept, _)| kept == source) {
                return blocks.clone();
            }
        } else {
            if let Some(blocks) = kept.now.get(source) {
                return blocks.clone();
            }
            if let Some((source, blocks)) = kept.before.remove_entry(source) {
                kept.now.insert(source, blocks.clone());
                return blocks;
            }
        }
    }
    let mut text = normalized(source);
    if streaming {
        text = with_last_line_settled(without_unsettled_table(&text));
    }
    let blocks = Arc::new(parse(&text, None));
    let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if streaming {
        if kept.streaming.len() >= KEPT_STREAMING {
            kept.streaming.pop_front();
        }
        kept.streaming
            .push_back((source.to_owned(), blocks.clone()));
    } else {
        if kept.now.len() >= KEPT_PER_GENERATION {
            kept.before = std::mem::take(&mut kept.now);
        }
        kept.now.insert(source.to_owned(), blocks.clone());
    }
    blocks
}

/// The source with `\r\n` and a lone `\r` read as the `\n` they end a line
/// with, so no `\r` reaches a heading, a cell or a code block's lines.
fn normalized(source: &str) -> String {
    if source.contains('\r') {
        source.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        source.to_owned()
    }
}

/// Text still streaming, less what could still become a table but is not
/// one yet: a last line starting with a pipe that no table holds, which
/// the next line may make a table's header, and a line with a pipe in it
/// with a delimiter row still being written under it (`|-`, `|---|` under
/// two columns, `--|`). Drawn as they arrive, they would read as a
/// paragraph of pipes or a heading and then jump into a table. A last line
/// with a pipe only inside it is drawn: agents write a paragraph as one
/// line, and holding every one that mentions `a | b` would hide it for as
/// long as it streams.
fn without_unsettled_table(source: &str) -> &str {
    let body = source.trim_end();
    let mut starts = vec![0];
    starts.extend(body.match_indices('\n').map(|(at, _)| at + 1));
    let lines: Vec<&str> = starts
        .iter()
        .enumerate()
        .map(|(n, &start)| {
            let end = starts.get(n + 1).map_or(body.len(), |next| next - 1);
            &body[start..end]
        })
        .collect();
    let last = lines.len() - 1;
    // Pipes in code being written are code; a row under a table's
    // delimiter row is that table's.
    if in_fence(&body[..starts[last]])
        || !lines[last].contains('|') && !is_delimiter_prefix(lines[last])
    {
        return source;
    }
    if in_table(&lines, last) {
        return source;
    }
    if last > 0
        && is_delimiter_prefix(lines[last])
        && lines[last - 1].contains('|')
        && !in_table(&lines, last - 1)
    {
        return &source[..starts[last - 1]];
    }
    if lines[last].trim_start().starts_with('|') {
        return &source[..starts[last]];
    }
    source
}

/// Whether text after these lines is in a block of code they opened.
fn in_fence(above: &str) -> bool {
    let fences = above.lines().filter(|line| {
        let line = line.trim_start();
        line.starts_with("```") || line.starts_with("~~~")
    });
    fences.count() % 2 == 1
}

/// Text still streaming with its last line as it will most likely read.
///
/// Drawn as it arrives, the "3" of a next item is a word of the item above
/// it, a dash under a paragraph makes that a heading, and a bold word shows
/// its asterisks until the last of them comes. Each is there for a moment
/// and then jumps. So a line that is only the start of a marker waits, and
/// what is open at the end of the line is closed.
fn with_last_line_settled(source: &str) -> String {
    let start = source.rfind('\n').map_or(0, |at| at + 1);
    let (above, line) = source.split_at(start);
    if in_fence(above) {
        return source.to_owned();
    }
    let marker = line.trim();
    let number = marker.trim_end_matches(['.', ')']);
    let waits = marker.chars().all(|c| "-+*_=#`~".contains(c))
        || marker.len() - number.len() < 2 && number.chars().all(|c| c.is_ascii_digit());
    if start > 0 && !marker.is_empty() && waits {
        return above.to_owned();
    }
    above.to_owned() + &closed(line)
}

/// A line cut off anywhere, with the bold, code or link it ends inside
/// closed; the marks themselves are dropped where nothing is in them yet.
fn closed(line: &str) -> String {
    let mut line = line.to_owned();
    // Where a bold begins that has not ended.
    let mut bold = None;
    // The start of a link's text, and where its target begins.
    let (mut label, mut target) = (None, None);
    let mut at = 0;
    while let Some(c) = line[at..].chars().next() {
        let rest = &line[at..];
        match c {
            '\\' => at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
            '`' => {
                let ticks = rest.len() - rest.trim_start_matches('`').len();
                let mark = "`".repeat(ticks);
                match rest[ticks..].find(&mark) {
                    Some(end) => at += 2 * ticks + end,
                    None if rest.len() == ticks => line.truncate(at),
                    None => {
                        line += &mark;
                        at = line.len();
                    }
                }
            }
            '*' if rest.starts_with("**") => {
                let opens = !rest[2..].starts_with(char::is_whitespace);
                bold = match bold {
                    Some(_) => None,
                    None => opens.then_some(at),
                };
                at += 2;
            }
            // `places[0]` is no link.
            '[' if target.is_none() && !line[..at].ends_with(char::is_alphanumeric) => {
                label = Some(at);
                at += 1;
            }
            ']' if label.is_some() && target.is_none() => {
                match rest.len() == 1 || rest.starts_with("](") {
                    true => target = Some(at),
                    false => label = None,
                }
                at += 1;
            }
            ')' => {
                (label, target) = (None, None);
                at += 1;
            }
            _ => at += c.len_utf8(),
        }
    }
    if let Some(label) = label {
        line.truncate(target.unwrap_or(line.len()));
        line.remove(label);
        bold = bold.map(|open| open - usize::from(open > label));
        bold = bold.filter(|open| *open < line.len());
    }
    // The first half of two asterisks.
    if line.ends_with('*') && !line.ends_with("**") {
        let before = &line[..line.len() - 1];
        if bold.is_some() || before.ends_with(char::is_whitespace) {
            line.pop();
        }
    }
    if let Some(open) = bold {
        line.truncate(line.trim_end().len());
        match line.len() <= open + 2 {
            true => line.truncate(open),
            false => line += "**",
        }
    }
    line
}

/// Whether line `at` belongs to a table: a line of its run of piped lines,
/// at or above it, is a delimiter row under a header with as many cells.
/// A header alone, with no delimiter row yet, is no table.
fn in_table(lines: &[&str], at: usize) -> bool {
    let mut line = at;
    while line > 0 && lines[line].contains('|') {
        let header = lines[line - 1];
        if is_delimiter(lines[line])
            && header.contains('|')
            && cells(header).len() == cells(lines[line]).len()
        {
            return true;
        }
        line -= 1;
    }
    false
}

/// A row's cells: between its pipes, less one leading and one trailing.
fn cells(line: &str) -> Vec<&str> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    line.split('|').collect()
}

/// A complete delimiter row: a pipe, and every cell dashes with an
/// optional colon at either end.
fn is_delimiter(line: &str) -> bool {
    line.contains('|')
        && cells(line).iter().all(|cell| {
            let cell = cell.trim();
            let cell = cell.strip_prefix(':').unwrap_or(cell);
            let cell = cell.strip_suffix(':').unwrap_or(cell);
            !cell.is_empty() && cell.chars().all(|c| c == '-')
        })
}

/// A line that could be a delimiter row still being written: only pipes,
/// dashes, colons and spaces, with a dash or a pipe among them.
fn is_delimiter_prefix(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty()
        && line.contains(['-', '|'])
        && line
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH
}

/// `source`'s blocks. A link to a relative path is from `folder`, when there
/// is one.
fn parse(source: &str, folder: Option<&str>) -> Vec<ProseBlock> {
    let linked = with_bare_urls_linked(source);
    let source = linked.as_deref().unwrap_or(source);
    let kept = with_stars_of_sums_kept(source);
    let source = kept.as_deref().unwrap_or(source);
    let mut builder = Builder {
        folder: folder.map(str::to_owned),
        ..Builder::default()
    };
    let mut fences = Fences::new(source);
    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        if let Some(unclosed) = fences.see(&event, range) {
            builder.unclosed = unclosed;
        }
        builder.event(event);
    }
    builder.finish()
}

/// The source with each bare web address in its prose written as an
/// autolink (`<https://…>`), or `None` when it has none.
///
/// GitHub reads a bare address before emphasis, so `_`, `~` and `(` inside
/// one are the address's. The parser reads emphasis first and splits its
/// text at each of them, and `https://x/__init__.py` would read as strong
/// words; finding addresses in its text events would see them cut. So the
/// addresses are found in the source, where the parser's first reading
/// says the text is prose: not code, not a link's own text or target, not
/// HTML. An address ends at whitespace or `<`, within its paragraph, cell
/// or heading, less the punctuation after it, as GitHub's does.
fn with_bare_urls_linked(source: &str) -> Option<String> {
    if !source.contains("http://") && !source.contains("https://") {
        return None;
    }
    let mut prose: Vec<Range<usize>> = Vec::new();
    let mut blocks: Vec<Range<usize>> = Vec::new();
    let mut inside = 0usize;
    let mut code = 0usize;
    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::TableCell) => {
                blocks.push(range);
            }
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => inside += 1,
            Event::End(TagEnd::Link | TagEnd::Image) => inside = inside.saturating_sub(1),
            Event::Start(Tag::CodeBlock(_)) => code += 1,
            Event::End(TagEnd::CodeBlock) => code = code.saturating_sub(1),
            Event::Text(_) if inside == 0 && code == 0 => prose.push(range),
            _ => {}
        }
    }
    let mut out = String::with_capacity(source.len() + 16);
    let mut copied = 0;
    let mut from = 0;
    while let Some(at) = find_url(&source[from..]).map(|at| from + at) {
        let in_prose = prose.iter().any(|text| text.contains(&at));
        let block_end = blocks
            .iter()
            .filter(|block| block.contains(&at))
            .map(|block| block.end)
            .min()
            .unwrap_or(source.len());
        let follows = source[..at].chars().next_back();
        let starts_word = matches!(
            follows,
            None | Some(' ' | '\t' | '\n' | '*' | '_' | '~' | '(' | '"' | '\'')
        );
        let end = at + url_end(&source[at..block_end]);
        let scheme = if source[at..].starts_with("https://") {
            8
        } else {
            7
        };
        if in_prose && starts_word && end > at + scheme {
            out.push_str(&source[copied..at]);
            out.push('<');
            out.push_str(&source[at..end]);
            out.push('>');
            copied = end;
        }
        from = end.max(at + 1);
    }
    if copied == 0 {
        return None;
    }
    out.push_str(&source[copied..]);
    Some(out)
}

/// The source with each `*` between two digits escaped, or `None` when it has
/// none: `1700*1024*1024` is a sum, which Markdown would read as 1700, an
/// emphasised 1024 and 1024.
fn with_stars_of_sums_kept(source: &str) -> Option<String> {
    let bytes = source.as_bytes();
    let of_a_sum = |at: usize| {
        let before = source[..at].trim_end_matches('*').as_bytes().last();
        let after = source[at..].trim_start_matches('*').as_bytes().first();
        bytes[at] == b'*'
            && [before, after]
                .iter()
                .all(|at| at.is_some_and(u8::is_ascii_digit))
    };
    let stars: Vec<usize> = (source.match_indices('*').map(|(at, _)| at))
        .filter(|at| of_a_sum(*at))
        .collect();
    if stars.is_empty() {
        return None;
    }
    // Where a backslash would be read as one.
    let as_written: Vec<Range<usize>> = Parser::new_ext(source, options())
        .into_offset_iter()
        .filter(|(event, _)| {
            matches!(
                event,
                Event::Code(_)
                    | Event::Html(_)
                    | Event::InlineHtml(_)
                    | Event::Start(
                        Tag::CodeBlock(_)
                            | Tag::Link {
                                link_type: LinkType::Autolink | LinkType::Email,
                                ..
                            }
                    )
            )
        })
        .map(|(_, range)| range)
        .collect();
    let mut out = String::with_capacity(source.len() + stars.len());
    let mut copied = 0;
    for at in stars {
        if !as_written.iter().any(|range| range.contains(&at)) {
            out.push_str(&source[copied..at]);
            out.push('\\');
            copied = at;
        }
    }
    out.push_str(&source[copied..]);
    Some(out)
}

/// Follows the parser's events for the fenced code block the source leaves
/// unclosed: in text still streaming, the block still being written.
///
/// The parser has already decided which lines are code (how far a closing
/// fence may be indented, that it must be as long as the opening, that a
/// quote's marker is not part of it), so the only thing read here is what
/// follows the block's last code: a block is closed when that holds a run
/// of its opening's fence character at least as long as the opening. Only
/// a closing fence can put one there. Comparing where the code ends with
/// where the block ends is not enough: the parser counts a trailing line
/// of indentation as the block's but emits it as no code.
///
/// An unclosed block is the one being written only when it runs to the
/// end of the text. A block a quote or list item ends before the text does
/// is finished; nothing more will join it.
struct Fences<'a> {
    source: &'a str,
    /// Where the text ends, less trailing whitespace.
    end: usize,
    /// The fenced block open now: its opening fence, where the block ends,
    /// and where its code ends.
    block: Option<(&'a str, usize, usize)>,
}

impl<'a> Fences<'a> {
    fn new(source: &'a str) -> Fences<'a> {
        Fences {
            source,
            end: source.trim_end().len(),
            block: None,
        }
    }

    /// Takes the next event; at a fenced block's end, says whether the
    /// block is unclosed.
    fn see(&mut self, event: &Event, range: Range<usize>) -> Option<bool> {
        match event {
            // Before any code, the block's code ends with its opening line.
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) => {
                let text = &self.source[range.clone()];
                let opening = text.find('\n').map_or(range.end, |at| range.start + at + 1);
                let text = text.trim_start();
                let mark = text.chars().next().unwrap_or('`');
                let fence = &text[..text.len() - text.trim_start_matches(mark).len()];
                self.block = Some((fence, range.end, opening));
                None
            }
            Event::Text(_) => {
                if let Some((_, _, code)) = &mut self.block {
                    *code = range.end;
                }
                None
            }
            Event::End(TagEnd::CodeBlock) => {
                let (fence, block, code) = self.block.take()?;
                let closed = self.source[code..block].contains(fence);
                Some(!closed && block >= self.end)
            }
            _ => None,
        }
    }
}

/// A block that holds blocks, open while its events arrive.
enum Open {
    Quote(Vec<ProseBlock>),
    List {
        ordered: bool,
        start: u64,
        depth: u32,
        tight: bool,
        items: Vec<ProseItem>,
    },
    Item {
        task: Option<bool>,
        blocks: Vec<ProseBlock>,
    },
}

#[derive(Default)]
struct Table {
    alignments: Vec<TableAlign>,
    header: Vec<Vec<InlineRun>>,
    rows: Vec<Vec<Vec<InlineRun>>>,
    row: Vec<Vec<InlineRun>>,
}

#[derive(Default)]
struct Builder {
    /// What a link to a relative path is from: set for a file, whose
    /// single newlines are spaces.
    folder: Option<String>,
    out: Vec<ProseBlock>,
    open: Vec<Open>,
    /// Inline text gathered for the paragraph, heading or cell under way.
    runs: Vec<InlineRun>,
    strong: usize,
    emphasis: usize,
    strikethrough: usize,
    heading: Option<u32>,
    /// Where the links open now go, innermost last. An image's words link
    /// where the link around it goes, as a badge's do, else to the image.
    links: Vec<String>,
    /// The code block being gathered: its language and its code.
    code: Option<(String, String, bool)>,
    /// The code block ending next is unclosed.
    unclosed: bool,
    table: Option<Table>,
}

impl Builder {
    fn push_block(&mut self, block: ProseBlock) {
        match self.open.last_mut() {
            Some(Open::Quote(blocks) | Open::Item { blocks, .. }) => blocks.push(block),
            // A list holds only items; anything else ends up in an item.
            Some(Open::List { .. }) | None => self.out.push(block),
        }
    }

    /// The inline text gathered so far as a paragraph: a tight list item's
    /// words, which come without a paragraph of their own, or a stray run
    /// such as an HTML block's.
    fn flush(&mut self) {
        let runs = coalesce(std::mem::take(&mut self.runs));
        if runs.iter().all(|run| run.text.trim().is_empty()) {
            return;
        }
        self.push_block(ProseBlock::Paragraph { text: runs });
    }

    fn run(&mut self, text: &str, code: bool, link: Option<String>) {
        let mut file = link.as_deref().and_then(FileLink::target);
        let link = link.filter(|_| file.is_none());
        if let (Some(file), Some(folder)) = (&mut file, &self.folder) {
            file.path = file_path(folder, &file.path);
        }
        self.styled(text, code, link, file);
    }

    fn styled(&mut self, text: &str, code: bool, link: Option<String>, file: Option<FileLink>) {
        if text.is_empty() {
            return;
        }
        self.runs.push(InlineRun {
            text: text.to_owned(),
            strong: self.strong > 0,
            emphasis: self.emphasis > 0,
            strikethrough: self.strikethrough > 0,
            code,
            link,
            file,
        });
    }

    fn link(&self) -> Option<String> {
        self.links.last().cloned()
    }

    /// HTML kept as its words, with the web addresses in it linked; those
    /// in prose came as autolinks.
    fn html(&mut self, text: &str) {
        if self.links.last().is_some() {
            self.run(text, false, self.link());
            return;
        }
        let mut rest = text;
        while let Some(at) = find_url(rest) {
            let (before, from) = rest.split_at(at);
            self.run(before, false, None);
            let end = url_end(from).max(1);
            let url = &from[..end];
            self.run(url, false, Some(url.to_owned()));
            rest = &from[end..];
        }
        self.run(rest, false, None);
    }

    fn event(&mut self, event: Event<'_>) {
        if let Some((_, code, _)) = &mut self.code {
            match event {
                Event::Text(text) => {
                    code.push_str(&text);
                    return;
                }
                Event::End(TagEnd::CodeBlock) => {}
                _ => return,
            }
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.run(&text, false, self.link()),
            Event::Code(code) => match self.link() {
                Some(link) => self.run(&code, true, Some(link)),
                None => self.styled(&code, true, None, FileLink::code(&code)),
            },
            // A file's single newline wraps its source; a reply's is a line.
            Event::SoftBreak if self.folder.is_some() => self.runs.push(InlineRun::plain(" ")),
            Event::SoftBreak | Event::HardBreak => self.runs.push(InlineRun::plain("\n")),
            // Markup amux does not draw is kept as its words.
            Event::Html(html) | Event::InlineHtml(html) => self.html(&html),
            Event::Rule => {
                self.flush();
                self.push_block(ProseBlock::Rule);
            }
            Event::TaskListMarker(done) => {
                if let Some(Open::Item { task, .. }) = self.open.last_mut() {
                    *task = Some(done);
                }
            }
            Event::FootnoteReference(name) => self.run(&format!("[{name}]"), false, self.link()),
            Event::InlineMath(text) | Event::DisplayMath(text) => self.run(&text, true, None),
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                self.flush();
                // A tight list's items hold their words bare; a paragraph
                // in an item says the list was written loose.
                if let [.., Open::List { tight, .. }, Open::Item { .. }] = self.open.as_mut_slice()
                {
                    *tight = false;
                }
            }
            Tag::HtmlBlock => self.flush(),
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(level as u32);
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.open.push(Open::Quote(Vec::new()));
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_owned()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((language, String::new(), false));
            }
            Tag::List(first) => {
                self.flush();
                let depth = self
                    .open
                    .iter()
                    .filter(|open| matches!(open, Open::List { .. }))
                    .count() as u32;
                self.open.push(Open::List {
                    ordered: first.is_some(),
                    start: first.unwrap_or(1),
                    depth,
                    tight: true,
                    items: Vec::new(),
                });
            }
            Tag::Item => {
                self.flush();
                self.open.push(Open::Item {
                    task: None,
                    blocks: Vec::new(),
                });
            }
            Tag::Table(alignments) => {
                self.flush();
                self.table = Some(Table {
                    alignments: alignments
                        .into_iter()
                        .map(|alignment| match alignment {
                            Alignment::None => TableAlign::None,
                            Alignment::Left => TableAlign::Left,
                            Alignment::Center => TableAlign::Center,
                            Alignment::Right => TableAlign::Right,
                        })
                        .collect(),
                    ..Table::default()
                });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.row.clear();
                }
            }
            Tag::TableCell => self.runs.clear(),
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strong => self.strong += 1,
            Tag::Strikethrough => self.strikethrough += 1,
            // An address in angle brackets that is an email address is
            // written to send mail to it.
            Tag::Link {
                link_type: LinkType::Email,
                dest_url,
                ..
            } => self.links.push(format!("mailto:{dest_url}")),
            Tag::Link { dest_url, .. } => self.links.push(dest_url.into_string()),
            // An image is drawn as its words, linking where the link
            // around it goes, else to the image.
            Tag::Image { dest_url, .. } => {
                let target = self.link().unwrap_or_else(|| dest_url.into_string());
                self.links.push(target);
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.flush(),
            TagEnd::Heading(_) => {
                let runs = coalesce(std::mem::take(&mut self.runs));
                let level = self.heading.take().unwrap_or(1);
                self.push_block(ProseBlock::Heading { level, text: runs });
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                if let Some(Open::Quote(blocks)) = self.open.pop() {
                    self.push_block(ProseBlock::Quote { blocks });
                }
            }
            TagEnd::CodeBlock => {
                let unclosed = std::mem::take(&mut self.unclosed);
                if let Some((language, mut code, _)) = self.code.take() {
                    // A finished block's last line ends with the newline
                    // before its closing fence, which is no line of its own.
                    if !unclosed && code.ends_with('\n') {
                        code.pop();
                    }
                    self.push_block(ProseBlock::Code {
                        language,
                        code,
                        closed: !unclosed,
                    });
                }
            }
            TagEnd::List(_) => {
                self.flush();
                if let Some(Open::List {
                    ordered,
                    start,
                    depth,
                    tight,
                    items,
                }) = self.open.pop()
                {
                    self.push_block(ProseBlock::List {
                        ordered,
                        start,
                        depth,
                        tight,
                        items,
                    });
                }
            }
            TagEnd::Item => {
                self.flush();
                if let Some(Open::Item { task, blocks }) = self.open.pop()
                    && let Some(Open::List { items, .. }) = self.open.last_mut()
                {
                    items.push(ProseItem { task, blocks });
                }
            }
            TagEnd::TableCell => {
                let cell = coalesce(std::mem::take(&mut self.runs));
                if let Some(table) = &mut self.table {
                    table.row.push(cell);
                }
            }
            TagEnd::TableHead => {
                if let Some(table) = &mut self.table {
                    table.header = std::mem::take(&mut table.row);
                }
            }
            TagEnd::TableRow => {
                if let Some(table) = &mut self.table {
                    let row = std::mem::take(&mut table.row);
                    table.rows.push(row);
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.push_block(ProseBlock::Table {
                        alignments: table.alignments,
                        header: table.header,
                        rows: table.rows,
                    });
                }
            }
            TagEnd::Emphasis => self.emphasis = self.emphasis.saturating_sub(1),
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Strikethrough => self.strikethrough = self.strikethrough.saturating_sub(1),
            TagEnd::Link | TagEnd::Image => {
                self.links.pop();
            }
            _ => {}
        }
    }

    fn finish(mut self) -> Vec<ProseBlock> {
        self.flush();
        self.out
    }
}

/// Neighbouring runs of one style as one run, and no empty runs.
fn coalesce(runs: Vec<InlineRun>) -> Vec<InlineRun> {
    let mut out: Vec<InlineRun> = Vec::with_capacity(runs.len());
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.same_style(&run) => last.text.push_str(&run.text),
            _ => out.push(run),
        }
    }
    out
}

/// Where the next bare web address in `text` starts.
fn find_url(text: &str) -> Option<usize> {
    ["https://", "http://"]
        .iter()
        .filter_map(|scheme| text.find(scheme))
        .min()
}

/// How far a bare web address at the start of `text` runs: to whitespace
/// or `<`, less the sentence's punctuation after it. A closing parenthesis
/// is the address's while it closes one the address opened, as in
/// `wiki/Rust_(lang)`, and the sentence's when it does not, as in
/// `(see https://x)`.
fn url_end(text: &str) -> usize {
    let end = text
        .find(|c: char| c.is_whitespace() || c == '<')
        .unwrap_or(text.len());
    let mut url = &text[..end];
    loop {
        let trimmed =
            url.trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_', '~', '\'', '"']);
        let unbalanced =
            trimmed.ends_with(')') && trimmed.matches(')').count() > trimmed.matches('(').count();
        url = if unbalanced {
            &trimmed[..trimmed.len() - 1]
        } else {
            trimmed
        };
        if !unbalanced {
            return url.len();
        }
    }
}

mod gallery;
pub use gallery::{GALLERY, gallery};

#[cfg(test)]
mod tests;
