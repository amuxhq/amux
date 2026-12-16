# Prose

How every client sets the markdown an agent writes, a person sends and a file
holds. The structure is shared: `ui-format`'s parser
(`crates/ui-format/src/markdown.rs`) reads the text once into blocks
(`ProseBlock`) and styled runs (`InlineRun`), and every client draws those. The
measurements are each client's to apply with its own text engine, from the one
set of proportions below, so the Mac, the iPhone and Android read as one design
at three body sizes. The terminal keeps the structure and sets it in cells.

## What the parse already decides

- **Line breaks.** A single newline in a reply or a message is a line break:
  agents write logs and "one per line" answers that way, as Claude's and Codex's
  own interfaces draw them. A single newline in a markdown file is a space, as
  CommonMark reads it: files are wrapped at a column for their source. Either
  way a line break is a `\n` inside a run and stays inside its paragraph. It is
  drawn as a new line at the paragraph's own line spacing, never with the space
  that parts blocks.
- **Tight and loose lists.** `List.tight` says whether the list was written
  without blank lines between its items. A tight list's items sit close; a
  loose list's are parted as paragraphs are.
- **Depth.** A list knows how many lists hold it, and a block inside an item is
  the item's: it hangs from the item's text edge, never from the margin.

## Proportions

`B` is the body size: 15 pt on the Mac, the reader's body size on the phones
(16 at the default). `G`, the gap between blocks, is `0.75 B`.

| Element | Size and face | Space |
| --- | --- | --- |
| Paragraph | `B`, line spacing `0.3 B` | `G` after |
| Heading 1 | `1.33 B` semibold | `1.6 G` above, `0.5 G` below |
| Heading 2 | `1.15 B` semibold | as heading 1 |
| Heading 3 | `1.05 B` semibold | as heading 1 |
| Heading 4 | `B` semibold | as heading 1 |
| Heading 5, 6 | `B` semibold, secondary ink | as heading 1 |
| List item | `B` | tight: `0.25 G` between items; loose: `G` |
| List marker | `B`, secondary ink; numbers right-aligned in tabular digits | marker column as wide as the widest marker, then `0.45 B` |
| Inline code | mono at `0.87 B`, the code ink, no ground | breaks only after a `/`, and at its spaces past 24 characters |
| Code block | mono at `0.87 B` on the well, unwrapped, scrolling sideways | `G` around; a header only for a named language |
| Quote | `B`, secondary ink, a 3 pt bar, text `0.85 B` in | `G` between its blocks |
| Table | `0.93 B`; header semibold in full ink | rows `0.5 G` above and below their text; columns `1.2 B` apart |
| Rule | a hairline | `1.5 G` above and below |

Headings are closer to what they head than to what came before, so a section
reads as one piece. Heading 5 and 6 are rare enough to share one look.

A table is set a step under the prose so a row of several cells reads as one
line of a ledger, and every style inside a cell (strong, emphasis, code) is
sized from the cell's own text: a strong lead in a cell is never larger than
the words after it.

Columns take their width from what they hold. A table whose words all fit on
one line is only as wide as they are. Otherwise each column takes what its
words need up to an even share of the room, and the columns that need more
share what the others leave, so a column of numbers or names stays on one line
and the columns of sentences split the rest. A word wider than an even share of
the room (and never more than 40% of it) breaks inside itself, so one long
address cannot squeeze the sentences beside it into a word a line; a code span
held together wider than its column breaks where the text engine would and
after a `.` or a `:`, never inside a word such as a port number nor after a
`$` or an opening bracket. A table with too many columns even for that scrolls sideways.
The header sits over a rule in the line colour; rows are parted by fainter
hairlines.

## The gallery

`crates/ui-format/src/markdown/gallery.rs` lists the gallery: every form a
reply or a file can take. `cargo run -p ios-tools -- markdown-fixtures` parses
it into `markdown-fixtures.json` for clients that draw without the bridge. Each client draws it:

- the Mac: the `chat.markdown` story (`just mac storybook capture --only
  chat.markdown`), in a window tall enough for the whole feed;
- the terminal: the `chat.markdown` story (`just storybook capture`);
- Android: the `chat.markdown` storybook story (`just android storybook
  chat.markdown`).

A change to how prose is set is judged on the gallery on every client.

## Rejected

- **Laying prose out in Rust and painting positioned glyphs.** The parse is
  already the shared token layer. Laying out in Rust would mean shaping text
  with the bundled faces there and giving up what each platform's text view
  gives for free: selection, copying, VoiceOver and TalkBack, Dynamic Type and
  link taps. The terminal lays out in cells regardless.
- **Sizes sent from Rust.** The body size and its conventions are each
  platform's; the proportions are shared, the points are not.
