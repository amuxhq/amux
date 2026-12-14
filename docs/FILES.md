# Files

*For developers changing how a person looks through a device's folders and files: the calls on its host, searching, what a client keeps, choosing a folder for a new agent, and the size code is drawn at.*

A person can look through the files on any of their devices, from any client:
from a chat, starting in the agent's repository; from a path an agent wrote;
or from the device's own page, starting at home. It reads and never writes.
Changing a file is an agent's work, or an editor's.

## Where it lives

| Concern | Where |
| --- | --- |
| The calls | `FileService` in [`proto/amux/v1/file_service.proto`](../proto/amux/v1/file_service.proto) ([the table](WIRE.md#where-clients-call)) |
| Who may call | [`crates/node/src/api/host/files.rs`](../crates/node/src/api/host/files.rs) |
| Folders, joined folders, the disk's refusals, reading a file | [`crates/node/src/files.rs`](../crates/node/src/files.rs) |
| A repository's names, what Git ignores, searching its text | [`crates/git-facts/src/browse.rs`](../crates/git-facts/src/browse.rs) |
| Which lines an agent changed | `GetChanges` with `lines_of` ([changes](WIRE.md#changes)) |
| The calls, addressed to a host | `HostFiles` in [`crates/client/src/files.rs`](../crates/client/src/files.rs), from `Host::files()` or `Agent::files()` |
| One look: what is open, what is searched, what is marked | `ui_runtime::files::Files` in [`crates/ui-runtime/src/files.rs`](../crates/ui-runtime/src/files.rs) |
| The tree, pages, results, choices and problems as values | [`crates/ui-view/src/files.rs`](../crates/ui-view/src/files.rs) |
| Matching names | [`crates/ui-view/src/find.rs`](../crates/ui-view/src/find.rs) |
| A file ready to draw: coloured code, a markdown page, a picture, its functions | [`crates/ui-view/src/file_page.rs`](../crates/ui-view/src/file_page.rs) |
| The apps' look | `app_runtime::FilesSession` ([`crates/app-runtime/src/files.rs`](../crates/app-runtime/src/files.rs)), `AmuxFiles` in [`crates/app-bridge/src/lib.rs`](../crates/app-bridge/src/lib.rs) |
| Drawing it | [the terminal](TERMINAL.md#files), [the Mac](MAC.md#files), [the iPhone](IOS.md#files), [Android](ANDROID.md#files) |
| Limits and their reasons | [parameters](PARAMETERS.md) |

## One look

`Files` is one look through one host's files, for one agent or for the host
itself. It holds the folders listed so far, which are open, the repository's
names, the search under way and what the agent changed, and hands a client
what moved since it last asked (`take`, a `FilesDelta`). Clients draw it; none
decides what is listed, matched, marked or offered.

**Nothing is watched.** A folder or a file is the disk as it was when asked
for, and a file's page never moves under its reader. The person asks again
with Refresh, which reads the open folders, the names and what changed. One thing is
read again by itself: when the agent's change totals on its row move, the
open folders and its marks are, so a file it has just written is listed.

**A problem is said where the content would be.** Each call that failed leaves
a `FilesProblem` on the folder, file or search it was about, and each client
words it:

| Problem | When |
| --- | --- |
| `Offline` | The host could not be reached |
| `Gone` | Nothing is there any more |
| `NotAllowed` | The account amux runs as there may not read it |
| `Ask` | macOS keeps it from amux until a person allows it on that Mac's own screen |
| `NotAFile`, `NotAFolder` | A link said one and the disk has the other |
| `Failed` | Anything else, with the reason |

macOS holds a read of Desktop, Documents, Downloads or another disk open for
as long as its question is on the screen, so the host waits 5 s and then
answers with the `SYSTEM_PERMISSION` reason while the question stands. A
person at another device is told where to look.

## Searching

One field finds both names and text.

**Names are matched on the client.** The host answers every file name of the
repository once per look (`ListRepositoryFiles`: tracked or new, without what
Git ignores), and each keystroke is matched against them locally, so typing
never waits on the network. The order is fixed (`Names::find`): a name
holding the words as typed, a path holding them, a name with their letters in
order, then a path holding every word in any order. What stands before a `/`
narrows by folder: `view/fp` is `fp` in folders like `view`. A file the agent
changed counts as a little nearer than it is.

**Text is found on the host.** Once at least three letters have stood still
for a moment, `SearchText` runs `git grep` over the same files and streams the
lines as it finds them; a new word ends the call, which ends the search on the
host. While more is typed, the lines already found are narrowed locally, so
the list does not empty between searches. Outside a repository there is no
text search, and the field narrows the rows listed.

With no words yet the field offers the files the agent changed and those
opened lately.

## A file

`ReadFile` streams the file whole. The page takes up to 8 MiB of text or a
picture up to 64 MiB and ends the call there; saving a file reads all of it.
The page's colouring, its markdown and its definitions are worked out on the
client from what was read ([highlighting](HIGHLIGHTING.md)); the definitions
say which function the line at the top of the screen is in.

Lines the agent changed are marked from the same comparison its review runs
(`GetChanges`, so from where its branch left its base), as the working tree
holds them. The file's counts open its change in the review, on All changes
where it has not changed since the last round, and a file's head
in the review opens the whole file at the line being read. `read_from_top`
takes a path as the review names it, from the repository's top.

**A reference in a message is plain text**, `src/main.rs:12-18` from the
repository's top, since that is all the agent needs: it has the file. Files
does not attach contents, and a comment belongs to a review, not to a file.

## Choosing a folder

A new agent's folder is picked with the same parts (`Files::choose`,
`FolderChoices`): the folders already used on the host, narrowed as words are
typed; the folders a typed path leads to; or the host's folders from home, a
level at a time. A repository or a folder used before is taken in one press and any
other opens. A folder that is not in a repository says so, because a new
workspace can only be made from one.

## The size of code

Code in Files, Review and terminals is drawn at one size, kept per device: 14
points on the Mac and 13 on a phone to begin with. Markdown in Files scales
with it. Chat, lists and controls do not: they follow the system's text size.
The terminal client draws in its terminal's own size. Changing it keeps the
line being read where it is.

Long lines wrap under their own indentation on every client, and a phone
leaves out the indentation every line shown shares.

## Rejected alternatives

**Watching folders.** It costs a watcher per folder open on any client, on a
host whose agents write constantly, to move a list under its reader.

**Keeping a person to the agent's folder.** They could start an agent there
that reads anything they can, so a limit would only be in the way. An agent is
refused instead: it has its own tools and its own permissions.

**Matching names on the host.** A round trip per letter over a relay, to save
one answer of a few hundred kilobytes.

**`ripgrep`, shipped or required.** `git grep` searches the same files the
names list holds, honours the same ignore rules, and is already there: Git is
the one program amux needs on a host.

**An index of text.** It would have to be kept current on a tree agents keep
changing, for searches that already answer in well under a second.

**Naming files with `@` in the message box.** Providers read `@` in their own
ways, and a path is enough.

## Tests

| What | Where | Run |
| --- | --- | --- |
| Folders joined, ignored and unreadable, limits, names, text found, cut and abandoned, a file past 8 MiB whole and ended early, agents and phones refused | [`crates/node/tests/files.rs`](../crates/node/tests/files.rs), [`crates/git-facts/tests/browse.rs`](../crates/git-facts/tests/browse.rs) | `just test-crate node`, `just test-crate git-facts` |
| Ranking, the tree, pages, choices | beside [`find.rs`](../crates/ui-view/src/find.rs) and [`files.rs`](../crates/ui-view/src/files.rs) | `just test-crate ui-view` |
| One look against a host: opening, searching, refreshing, marks following the agent | [`crates/ui-runtime/tests/files.rs`](../crates/ui-runtime/tests/files.rs) | `just test-crate ui-runtime` |
| The terminal's keys and drawing, and a person on one device reading another's files over a link | [`crates/tui/src/tests/files.rs`](../crates/tui/src/tests/files.rs), [`crates/tui/tests/served.rs`](../crates/tui/tests/served.rs) | `just test-tui` |
