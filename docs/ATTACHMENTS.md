# Attachments and blobs

*For developers changing how images, files, pasted text, sent reviews and page reviews travel between people, agents and clients.*

amux has one attachment type, one store of bytes and one way in. An
attachment sits at a position in text, on a person's prompt and on an agent's
item alike. Its bytes, when it has any, are a **blob**: a file named by its
SHA-256 in the agent's own directory. Models read attachments as files; clients
fetch bytes only when they draw them.

The pieces are:

- `wire::Attachment`, `wire::BlobRef` and friends in
  [`proto/amux/v1/records.proto`](../proto/amux/v1/records.proto).
- The [`attachments`](../crates/attachments/src/lib.rs) crate: positioned
  text and the `<amux-attachment>` element a model sees.
- The daemon's blob calls in
  [`crates/node/src/blobs.rs`](../crates/node/src/blobs.rs): `PutBlob`,
  which the agent's own host answers (`AgentService`), and `GetBlob`, which
  the node a client is attached to answers from its copy
  (`SessionService`).

## Shape

An attachment is one of four kinds:

| Kind | Carries | Bytes |
| --- | --- | --- |
| `image` | a `BlobRef` | a blob |
| `file` | a `BlobRef` | a blob |
| `text` | an `InlineText`: a name and the text | inline, no blob |
| `page` | a `PageReview`: a web page's address and title, and a person's comments on it | each dragged box's screenshot, a blob |

A `BlobRef` is the SHA-256 of the bytes (32 bytes), a name, a mime type, a
size, and for a picture its width and height in pixels, so a client leaves its
room before the bytes arrive. Whoever makes the reference reads them from the
picture's header (`attachments::blob_ref`), as it is shown: turned, for a
photograph whose EXIF data says it was stored on its side. Both are 0 for
anything that is not an image by [`native_image`](#bytes-and-metadata), and for
one whose header cannot be read. The name belongs to the reference, not to the bytes: the same bytes
attached twice under two names are one file with two references.

Text that carries attachments marks each one's position with U+FFFC, the
object replacement character, and lists the attachments in order beside it.
`PromptInput`, `QueuedInput` and `Item` all have this shape: `text` with one
placeholder per attachment, and `attachments`. A client splits the text at its
placeholders (`ui_format::segments`) and draws each attachment from its
reference alone (`ui_format::AttachmentView`): the name, type and size of an
image or file, the line count of pasted text, and the comment count of a
sent review or a page review. No bytes are needed to draw a row.

A **sent review** is a `text` attachment named `review`, holding what the
agent reads, whose `review` says which review's comments it sends
([below](#sent-reviews)). There is no review kind: it reads as text to
whoever only wants the words.

An attachment also carries an `experimental` map, as an agent row does
([experiments](WIRE.md#experiments)): entries an experiment adds, each keyed
by its version, which a build that knows none of them ignores, so the
attachment still reads as its kind.

A `PageComment` is anchored on a block of the page, a `PageElement`: a CSS
selector, its visible text cut short, and where the page says it was drawn
from (`path:line`), when it says. A comment on a selected phrase adds the
quote; one on a dragged box adds its screenshot. A page review names as many
blobs as it has boxes, so code that brings or checks an attachment's bytes asks
`attachments::blobs` for every one, never for one. The browser extension makes
them ([Browser extension](BROWSER.md)).

## The element

A model reads attachments as `<amux-attachment>` elements in its
conversation. The syntax is formatted and parsed only by the `attachments`
crate, and it exists only inside the model's conversation: clients never see
element syntax or a host-local path.

```text
<amux-attachment kind="image" hash="sha256:…" name="shot.png" mime="image/png" size="1204" width="1280" height="800" path="/…/blobs/…"/>
<amux-attachment kind="file" hash="sha256:…" name="trace.json" mime="application/json" size="8192" path="/…"/>
<amux-attachment kind="text" name="pasted-1">the pasted text…</amux-attachment>
<amux-attachment kind="page" url="http://localhost:5173/pricing" title="Pricing" comments="2">…</amux-attachment>
```

- `hash` is `sha256:` and 64 lowercase hex digits.
- `path` is where the bytes are on the host that formatted the element, so a
  provider can open the file. The parser accepts it and ignores it: a blob is
  identified by its hash.
- A page review's body is its comments, each a heading that counts the bytes
  of every line it has, then those lines in a fixed order as `label: value`,
  so the model reads labelled fields and no value can be taken for the next
  line. A line with an empty value is left out. A box's screenshot adds its
  hash, size, width and height to the heading and its name, type and path as lines:

  ```text
  ## comment selector-bytes=8 element-bytes=13 quote-bytes=7 text-bytes=19
  selector: #pricing
  element: Pricing cards
  quote: monthly
  text: Say annual pricing.
  ## comment selector-bytes=4 image-hash=sha256:… image-size=1208 image-width=1280 image-height=800 image-bytes=12 image-mime-bytes=9 image-path-bytes=14 text-bytes=7
  selector: main
  image: region-2.png
  image-mime: image/png
  image-path: /…/blobs/…
  text: Tighter
  ```

- Attribute values escape every XML-significant character (`&`, `<`, `>`,
  `"` and a newline). A body escapes only what the parser would read as
  markup: a `<` that opens or closes an `amux-attachment` element, and an `&`
  followed by what is shaped like a character reference (letters, digits or
  `#`, then `;`). Everything else reaches the model as written, so code reads
  `if a < b && c > d` rather than `&lt;` and `&amp;`: models quoted entities
  back literally when asked to quote the code, or stopped to explain
  decoding them. The parser reads XML's five named entities and decimal
  references wherever they are, so a body that writes `&lt;`, `&gt;` or
  `&amp;` for a character parses to the same text as one that does not.

`attachments::format` turns positioned text into the text a model reads, each
placeholder replaced by its element with blob paths under the agent's blob
directory; `attachments::pieces` does the same but keeps each element apart,
so a caller can put a native image block right after an element.
`attachments::parse` goes the other way. Each valid element becomes a
placeholder and an attachment. A candidate that does not parse (unterminated,
nested, an unknown kind, a bad hash, an unknown or repeated attribute, a
malformed body) stays in the text exactly as written and is reported with its
byte offset, and scanning resumes just after its opening marker, so a later
valid element is still found. A stray U+FFFC in the text itself is replaced
with U+FFFD and reported. The parser never drops text.

An attachment kind a later build added decodes here as no kind at all, and
`attachments::format` would drop it without a word, so a send holding one is
refused rather than delivered short: by the interpreter for a prompt, since a
daemon never reads one, and by the recipient's daemon for a message or a first
prompt. The client puts the words back in the composer with the reason.
`attachments::validate` checks a positioned value's shape: one placeholder
per attachment, every attachment set, every blob named by a 32-byte hash.

The agent side formats elements when it hands a prompt to a provider, and
the interpreters parse them back out of a model's finished reply
(`parse_reply` in [`shared.rs`](../crates/interpret/src/shared.rs), for every kind): each element becomes the
placeholder and an attachment on the reply's item, so clients draw the file
where the model put it. A reply still streaming shows its text as written
until it completes. A malformed element stays text.

## Bytes and metadata

A blob's only home is its agent's directory:

```text
<data_dir>/profiles/<profile>/agents/<agent>/blobs/<sha256 hex>
<data_dir>/profiles/<profile>/replicas/<host>/agents/<agent>/blobs/<sha256 hex>
```

The first is an agent this host runs; the second is a blob of another host's
agent that this host fetched. There is no profile-level blob directory and no
table: name, mime and size are on the reference in the input or item, and a
blob lives as long as its directory. Bytes are never in SQLite, because two of
the three providers read attachments from a path and every non-image file can
only be read that way. A blob is written to a temporary name and renamed into
place, so a reader sees the whole file or none, and the same bytes written
twice are one file. The same bytes sent to two agents are stored twice.

Whoever has the bytes writes them into the agent's directory, and the two
paths end in the same place.

![Two lanes, one home. Whoever has the bytes writes them into the agent's directory: the daemon for a person, the agent side for the model. References travel in inputs and items; clients fetch lazily; the daemon does nothing at ingest.](figures/two-lanes.svg)

**A person's attachment.** The client calls `PutBlob(agent, name, mime,
bytes)`; the daemon hashes the bytes, writes the file into that agent's
directory and returns the `BlobRef`. The client puts the reference in its
draft at the cursor, and the prompt goes out through `SendInput` with the
reference in its attachments. The terminal attaches a clipboard image or a
copied file path with Ctrl+V, and both clients turn a paste of eight lines or
1000 characters into a `text` attachment (`ui_format::pastes_as_attachment`);
the apps read picked files off the main thread, the phones' handing the bytes to
`PhoneApp::file_read`, and `app-core` / `app-driver` stores bytes with `PutBlob`.
The Mac, iPhone and Android apps draw the draft's attachments among its words,
at the caret, so they name a file by its own hash and show it at once while
`PutBlob` runs behind; sending waits for it. A first message written on an
app's or the terminal's New Agent page holds its files on the client until the
agent exists, and goes with the start (`app-core`'s new-agent flow): words
alone ride in the
`CreateAgent` as its first prompt, so nothing can come between the agent and
them; with files, the agent is created, the files stored and then the message
sent. The agent's chat is open meanwhile, drawing the message's pictures from
the held bytes. A file attached in that chat before the agent exists is held
the same way, by its session: it is the person's to send at once, and it is
stored once the agent is made, before any message that carries it goes. A file
that cannot be stored keeps its message from going: the chat gives the message
back whole, as a prompt the agent refused, saying why, and sending it again
tries the file again. With no chat showing it, a first message waits as the
agent's draft. If the host refuses the agent, its files go back to the New
Agent page with the words
([Starting an agent](CLIENT.md#starting-an-agent)). `PutBlob` for another host's agent is addressed to
that host and carried there, since only the agent's own host writes its directory; that host holds the
attachment limit.

**What counts as an image.** One rule, `attachments::native_image`: an
attachment is an image only if its bytes are PNG, JPEG, GIF or WebP, the
types both Claude and Codex read natively, and its type is the one the
bytes say. Anything else (SVG, HEIC, TIFF, a misnamed file) is a file the
model opens from its element's path. The agent applies the rule to every
image it hands a provider, whatever the label; the terminal's paste and the
`attach_file` tool use it to decide image or file. The phone cannot call it, so
its pickers keep to the same types: a photo that is a PNG or GIF keeps its
bytes, any other is re-encoded as JPEG (which drops its location), each is
named `photo-<n>` with its type's extension, and one that cannot be read is
sent as a file; a picked file in an image type no provider reads is
converted (PNG if it has transparency, else JPEG), and one that cannot be
decoded (SVG) goes as a file.

**A model's attachment.** The `attach_file` tool reads a file on the agent's host,
hashes it, writes it into the agent's directory and returns the element that
names it ([agent tools](AGENT_TOOLS.md#attach_file)); no daemon call is made. The
tool's own step carries the attachment, read from the element it returned
(whose path is this host's, so it is not shown as text). The model may also
put the element in its reply, and the interpreter turns it into an
attachment on the reply's item when the reply completes. The daemon does
nothing at ingest.

**What stays in view.** A turn's record names the items holding what the agent
presented outside its reply (`Turn.presented`: a generated image, a file from
`attach_file`). Once the turn folds, the feed draws those files under the
turn's line, above the answer, and only there when nothing else the turn draws
shows them: a file the answer names draws in the answer, and an opened turn's
image step draws its own picture.

**What an agent presents.** Anything an agent deliberately shows a person
becomes an attachment, so every device can see it; what a tool saw is not
presented and never becomes one. An image a Claude tool read stays inside the
tool's result (a step recorded before this rule may still carry such images,
and it still draws them), as does one Codex viewed, and so do the images and
files inside an ACP agent's tool calls. An image Codex generated is presented:
its step carries it. An ACP agent's reply can
carry content blocks besides text. Those that hold bytes the agent sent
itself become an attachment at its place in the reply's text:

| Block in a reply | What the reply's item gets |
| --- | --- |
| `image` | The bytes decoded from base64 and written as a blob with the step, the agent process writing it before it journals the step, and an image attachment named `image-<n>` with its type's extension. |
| `audio` | The same, as a file attachment named `audio-<n>`. |
| `resource` (embedded) | Its text or bytes as a file attachment, named from the URI's last segment, with its type. |
| `resource_link` | The link's name and URI as text, a local file's too. |

A link to a local file is never read. Storing it would copy a file the
agent only names into the agent's blobs, which the agent reads without
asking and every device is sent, around the permission the `attach_file` tool
asks for; an agent that means to show a file calls `attach_file`.

The words of the reply also go through the element reader when the reply
completes, as Claude's and Codex's do, so an element a model writes there
becomes an attachment. A conversation an ACP agent replays when it is
reopened is not drawn again, so nothing is attached twice, and a blob is
named by its hash, so the same bytes are one file.

**Reading.** `GetBlob(agent, hash)` reads the file whenever a client asks, from
the node it is attached to. On a host holding a replica, a blob fetched
before is read from the replica directory; otherwise the node asks the
agent's own host for it with `PeerService.FetchBlob`, as itself, checks the
bytes against the hash, and keeps them under the replica for the next
reader. The client's call is never passed on. So a blob behaves like an item: written locally by the agent side,
readable once the reference reaches a client, and the agent can keep
attaching while its daemon is away.

**Clients.** A chat asks for bytes only when it draws them, except those of an
image whose size it does not know (below). In `app-core`, a
blob request checks whether the open chat has fetched `hash`, and otherwise
asks `app-driver` to run `GetBlob`; the rows that show the attachment draw a
placeholder from the reference and update when the fetch lands. Fetched bytes
are held in memory for as long as the chat is open. The desktop app reads
them from its core, and the phones' through `PhoneApp::blob`.

An image at or under `ui_format::THUMBNAIL_SIZE_LIMIT` is fetched when it is drawn.
Its box takes the image's shape from the reference, so it is the same before and after
the image lands and nothing around it moves. A reference may carry no size: a model that
writes an element out again can leave it out, and so does an amux from before references had
one. For those `app-core` reads the image itself, newest first and a few at a time, while the
chat is open, takes the size from its header and puts it on the row (`SessionFollow::picture_size`),
so no client does anything for it: the row is a chip until then and the picture after, and
each client's list keeps the reader's place as it does for any row that grows. An image whose
header cannot be read, or one over the limit, stays a chip. A video (`AttachmentView::Video`, a
file whose type or name says it is one) goes by the same limit and stands where
a picture would, drawn by one of its frames with a play button and its length;
a tap plays it. On the Mac and the iPhone its size and length are read from the
file's own header in the pass that lays the message out, and one without such a
header (WebM) stays a chip. An image or a video over the limit, and any other
file, is fetched only when it is opened. Opening saves the bytes under the
attachment's name and hands the file to the platform: Quick Look on the iPhone
(a video goes to the system's player, because Quick Look inside the app's own
page leaves one blank), and on a desktop the app the system picks, for the
kinds that only show their content.
Anything else is revealed in its folder, since an agent chooses the name and
`open` would run a `.command`.

The terminal client decides whether it can draw thumbnails from the environment
and the window-size ioctl. It does not ask the terminal with escape-sequence
queries through `ratatui-image`: that query reads stdin on its own thread and
can take a keypress from the event reader.

## Lifetimes

There is no expiry and there are no reference counts. A blob lives and dies
with the directory it sits in:

- An own agent's blobs go when the agent is deleted (`DeleteAgent`; its
  children follow by the family rule), or when own retention removes the agent: settled
  agents that have exited are removed whole, least recently active first, when the profile's
  own rows pass their budget (`OWN_BUDGET_BYTES`, 2 GiB).
- A review's snapshots are not blobs: they are git objects in
  `<agent dir>/review/objects` on the agent's host, which go with the agent's
  directory and when the review is started over
  ([reviews](REVIEWS.md#snapshots)).
- A replica's directory, blobs included, goes when its host stops listing the
  agent or is untrusted. Replica blob files also have a byte budget of their
  own, independent of rows, `REPLICA_BLOB_BUDGET_BYTES` (512 MiB), evicted least recently read first: a replica blob can always be
  fetched again from its origin. The one exception is the catalogue a
  replica's current snapshot names, which is never evicted, so the agent's
  picker keeps what it offers while its origin is away; once a newer
  snapshot names another, the old one is evicted like any blob.

## Delivery to providers

The agent process hands a prompt's attachments to its provider in the form
that provider reads (`crates/agent/src/provider.rs`):

| Kind | What the provider receives |
| --- | --- |
| `claude` | A user message whose text carries the elements with paths. When the prompt has images, the content is blocks instead: the text split at each image's element, with the image's bytes as a native image block right after it, typed by its bytes. An image whose bytes are not a native image gets no block. A page review's screenshots are images too, each a block after the review's element. |
| `codex` | The turn's input with each attachment appended after the text as its element text naming its blob's path, and an image whose bytes are a native image then as a `localImage` item naming the same path; a page review's screenshots follow its element the same way. |
| `acp` | A `session/prompt` whose text blocks carry each element with its path at its place. After an image's element comes an `image` block with its base64 bytes, when the agent's `initialize` said it takes images and the bytes are a native image. After a file's element (or a patch, or an image sent as no image block) comes an embedded `resource` block with its contents, text where they are UTF-8, when the agent said it takes embedded context. What the agent takes neither way reaches it as the element alone, and clients refuse an attachment the agent's capabilities rule out before it is uploaded. |

**Between agents.** An agent message carries attachments as a prompt does:
An `Envelope`'s message body holds positioned text and the ordered
attachments. The `message_agent` tool moves each element the model wrote (the
`attach_file` tool's) out of the text into the list, since an element names the
file by its path on the sender's host. Before the recipient's daemon hands
the message to its agent, it puts each file's bytes into the recipient's own
blobs: copied from the sending agent's directory when both run on that host,
else fetched with `PeerService.FetchBlob` from the sender's host and checked against the
hash; a file that cannot be brought refuses the message in words. The
recipient's interpreter hands the attachments on with the message, and its
agent process writes each element at its place with the path of the
recipient's own copy, exactly as for a person's prompt: in the user message
for Claude and in the injected message's text for Codex. The message's item, in the
sender's chat and in the recipient's, carries the attachments rather than
their elements.

## Sent reviews

A person's review of an agent's changes is written on the agent's host, and
reaches the agent only when the
person sends it ([reviews](REVIEWS.md)). While the review holds drafts the
composer shows a review chip, and a send with it reads the review from the
host again and adds the attachment `attachments::sent_review::attachment(summary,
comments)` builds (re-exported as `ui_format::sent_review`) from that answer's
drafts; the person's message is the summary beside it. The client builds it
because a host never rewrites a message: what the agent reads is what the
person sent.

It is a `text` attachment named `review`. Its text holds, for each comment,
the path, the lines, the definition they sit in, the code as a fenced `diff`
and the person's words, then the snapshot the line numbers are on and a
command that shows what changed since, writing nothing
([what the agent reads](REVIEWS.md#what-the-agent-reads)). The model reads
it as an ordinary `text` element, escaped as above; the `review_attachment`
live recordings of Claude and Codex check that each quotes the code
exactly and can run the command, Codex inside its read-only sandbox.

Its `review` is a `SentReview`: the review's id, the round the
client expects to close, the snapshot the text's lines are on with the base
commit it was shown against, and exactly the comments it sends, each with
the revision and anchor the text was written from. The agent's host reads it
when the agent takes the prompt or message, and marks sent those comments
still drafts at that revision, closing a round on that snapshot with the
input's id ([rounds](REVIEWS.md#rounds)); it never rewrites the attachment.
A client draws an attachment that has one as a sent review
(`AttachmentView::SentReview`, naming the input that holds it) that opens the
round that input closed. A message whose comments were all sent or edited
before the agent took it closed none, and opens the text the agent read, as
does one whose round the host no longer holds.

## Tests

- [`crates/attachments/tests/attachments.rs`](../crates/attachments/tests/attachments.rs):
  every kind round-trips through its element, the canonical spellings, and
  every way a candidate stays text.
- [`crates/node/tests/blobs.rs`](../crates/node/tests/blobs.rs): `PutBlob`
  writes the agent's directory, `GetBlob` reads own and replica files, and a
  failed write leaves nothing behind.
- The same attachments test file holds the body escaping
  (`a_body_escapes_only_what_reads_as_markup`) and a sent review's text;
  [`crates/node/tests/reviews.rs`](../crates/node/tests/reviews.rs) proves
  that an accepted send marks exactly the comments it names.
- [`crates/agent/tests/tools.rs`](../crates/agent/tests/tools.rs): the `attach_file`
  tool stores the file by its hash and answers its element without a daemon.
