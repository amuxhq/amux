# Terminals

Shells in a folder on a device, run on that device and opened from any client.

The device emulates the terminal and clients draw a grid of styled cells.
The device needs an emulator anyway, since a phone that comes back needs the
screen as it is now, not a log of bytes to replay; and once it has one, a
client needs none. What reaches a phone is bounded by its screen rather than
by what a build prints, a reconnect is one frame, and the device knows where
each command starts and ends, which is what drives the push, Send to chat and
moving the cursor with a tap.

## The terminal process

`amux internal terminal <dir>` runs one terminal, as
[`amux internal agent`](AGENT_PROCESS.md) runs one agent: it outlives daemon
restarts and updates, and the daemon dials its socket.

- `<profile dir>/terminals/<id>/` holds `spec` (the workspace's root, the
  shell, the first size), `lock` (held for the process's life), `sock`,
  `opener` (the agent it was last opened from, which a push names) and
  `terminal.log`. It goes when the terminal ends.
- Everything else is in memory: the screen, up to 10,000 lines of
  scrollback, the commands' marks, and what each view holds.
- The daemon is its only client. Each connection's first frame says what it
  is: the daemon's control connection, or one view, which the daemon pipes
  without reading.
- libghostty-vt (`crates/ghostty-vt`) does the emulation, on the one thread
  that owns the PTY. Its scrollback is bounded twice: by lines, and by 64 MB
  of pages, since its own default keeps a few hundred rows.

`crates/terminal-core` decides everything below in one step over typed inputs
and outputs, with no shell, socket or clock of its own, so a test plays the
shell and moves the time: `commands.rs` keeps the marks, `grid.rs` writes the
frames. `crates/terminal` is the process around it: `pty.rs` the PTY,
`shell.rs` the shell and its integration, and `host.rs` the loop that feeds
the core and does what it asks. `crates/node/src/terminals.rs` starts and finds them, and
`crates/node/src/api/host/terminals.rs` answers the calls.

### Shells

The person's login shell starts with amux's integration scripts
(`crates/terminal/shell/`) for zsh, bash 4.4 and later, fish and PowerShell.
They mark where prompts, commands and output begin (OSC 133) and the folder
(OSC 7), without writing to the person's own configuration. PowerShell is
handed its script as the text of the command it starts with, since the one that
comes with Windows runs no script files until somebody allows them. The text
stays plain: an encoded command looks like malware to antivirus programs.
PowerShell runs without marks under `AllSigned`, which is always somebody's
choice, and under `Restricted` where a company set it (`MachinePolicy` or
`UserPolicy`); so it does without PSReadLine, which alone says when a command
starts. fish 4 marks its own as well, and a person's startup files may bring another integration, so a
step marked twice counts once. Windows may draw a prompt again on another row
after a change of size, so as a command is run its mark is put beside its
prompt's words. Any other shell,
and the bash 3.2 macOS carries, runs without marks: there a terminal is at
its prompt when the shell is the PTY's foreground group, and has no commands
to copy, send or report. Windows has no foreground group, so there a shell
without marks is never known to be at its prompt, and closing its last view
leaves it running.

### When it ends

- Its shell exits, with ⌃D or `exit`. Every view of it closes. One whose
  shell exited before it showed a prompt, ran a command or was typed at keeps
  its last screen, marked ended, which says what went wrong.
- A person closes the last view of one waiting at its prompt. A view that
  only goes away (a tab switched, the phone in the background, the network
  lost, the daemon restarted) ends nothing: the three look the same at the
  socket, so a close is its own message.
- A person closes one they have no view of, such as a tab that was not
  showing, and nobody views it and it waits at its prompt.
- A person ends it, its worktree is deleted, or the last non-native agent
  in its folder is deleted (`ShellWork::FolderEmptied`).

When the terminal's process dies, killed or not, what runs in it ends: its end
of the PTY closes, and on Windows its job does. Windows starts the PowerShell
of Microsoft's store outside any job of its starter's, so there the console
is made before the process joins its job: the console's host then outlives it
by the moment it takes to end every program on the console.

Whether a shell is at its prompt and who views it are looked at in the step
that ends it, so a close that crosses with another device opening the
terminal, or with a command the shell has said it started, leaves it running.
Standalone terminals in folders with no agents are unaffected when agents in
other folders are deleted.

### Views and size

The open views form a stack, ordered by when each last opened, was focused
or typed; losing the focus moves nothing. The terminal takes the top view's size, so opening it on a phone
reflows it to the phone, and leaving gives the size back. A lower view draws
the grid at the size it has, says whose it is, and offers to take it back.

On Windows the history stays above the screen as that grows, where elsewhere
its last lines come down into it. The console between the shell and us keeps no
history: it draws its own screen again from the top, over whatever came down.

Elsewhere a shell at its prompt draws that again after a resize: it goes up as
many rows as the prompt took before, and clears from there. A prompt that
wrapped takes fewer rows in a wider window, which would send the shell up into
the output above. So the prompt is cleared as the screen is resized, and keeps
its number of rows. zsh and fish draw their whole prompt again, and say so in
their marks (`redraw=1`), by which the emulator does this. bash draws only the
last line, of which the emulator clears one row (`redraw=last`), so the core
makes the room for that line itself, once bash has marked a command. A shell
without marks, and bash 3.2, may still clear a line of output. So may zsh in a
window with fewer rows than its prompt: it draws nothing there, yet goes up as
if it had.

### Typing while it opens

What is typed, pasted or pressed on a phone's key row while a terminal opens
waits in one queue and reaches the shell in order once its device answers. A
terminal opened again whose device has not answered within a second is out of
reach: what waited is dropped, and so is anything typed until it answers, so a
command never runs minutes later with nobody looking. The app says that what was
typed was not sent, until something typed is sent again.

## The service

`amux.v1.TerminalService`, mounted on every device that runs agents, for
people only: an agent is answered `PERMISSION_DENIED`, and the service is
never mounted on an agent's tools socket. Every call addresses a folder by
`(host_id, folder)` (an empty `folder` addresses the host's home directory,
and subdirectories of a git repository keep separate terminal lists rather
than collapsing to the repository root). `CreateTerminal` and `TerminalOpen`
accept an optional `agent_id` for opener push metadata, and `CaptureTerminal`
requires `agent_id` to store large captures in that agent's blobs. Standalone
device-level terminals work with no agent at all (`client::Host::terminals`).

| Call | |
| --- | --- |
| `FollowTerminals` | The folder's terminals, then each change |
| `CreateTerminal`, `RenameTerminal` | |
| `EndTerminal` | Ends it, with whatever it runs and whoever views it |
| `CloseTerminal` | Ends it if it waits at its prompt with no view, and says whether it ended, was kept or had already gone |
| `AttachTerminal` | One view: frames one way, keys, pastes, acknowledgements, size and focus the other |
| `CaptureTerminal` | A command, rows or the screen as an attachment for an agent |

**Frames.** A frame carries the rows that changed since the last one the view
acknowledged, as runs of text with a style index, and the cursor, size, modes
and marks. At most one is unacknowledged; while it is, the device only
coalesces, so a slow link is sent fewer frames and never falls behind. A
client acknowledges a frame when its app has drawn it. Scrollback is fetched
in pages, each tagged with a generation that moves when the scrollback does.
A client that copies a command's output asks the device which rows it takes,
then fetches those it has not read, so a copy is whole however little of it
was scrolled past.

**Captures.** The device writes the attachment into the agent's own blobs:
text up to 8 KB travels in the message, the rest as a file. Either is plain
text an agent reads, headed with the command, its folder, exit status and
time, and carries a `TerminalCapture` in `Attachment.terminal_capture` for a
client that draws it as a card.

**Push.** A command that ran for 30 seconds or more and ended with no view
open is pushed to the person's phones, sealed like any other push
([push](CLOUD.md)).

## Clients

`crates/app-core/src/terminals/` is the shared client model: it applies frames,
keeps the scrollback pages read so far, finds links and paths, works out a
selection's text and the arrow keys a tap needs, and holds the phone's key
row. The apps draw what it hands over.

- **The desktop app** draws with `crates/desk-ui/src/tools/terminal`.
- **iPhone** draws with `AmuxTerminal` (in
  `apps/apple/Packages/AmuxCore`): the theme, the screen and its scrolling,
  and the painter. Its view is `TerminalGridView` in `AmuxFeatures`, a scroll view over the
  whole scrollback.
- **Android** draws with the Compose view in `apps/android/features`.

**Links.** The model marks addresses and paths in what the screen says, one
link even where the edge cuts it. The apps open them as they open a chat's: an
address that means the agent's machine in its [preview](TUNNELS.md#the-preview-proxy)
where it has one, an `.html` file as a page, any other file in the viewer, and
the rest in the system's browser. Each is also an accessibility action on the
grid, since a place on a canvas is nothing to VoiceOver or TalkBack.

Cells name palette colours and each client colours them, so two devices in
different appearances share one terminal. The sixteen named colours are One
Dark Pro's, and in light One Light's: the ones the apps draw code in, the same
in every client and in what the device answers a program that asks. Every
colour is held to a contrast of 3:1 as it is drawn, so one a program chose for
another background stays legible. Box-drawing characters, blocks and powerline
separators are drawn as shapes, so they meet at any size.

**Text size** is the one [code is drawn at](FILES.md#the-size-of-code) in
Files and Review too, kept per device: it fits a person's eyes and that
screen, not what one shell runs, so it is neither kept per terminal nor sent
to the other devices.

## Rejected

- **Emulating in each client**, with raw bytes on the wire. A reconnect needs
  an emulator on the device anyway, a build log costs a phone its whole size,
  and the phone apps would each carry an emulator and a Zig build.
- **Sending libghostty-vt's snapshots.** It promises no compatibility between
  its versions, and devices update apart.
- **A text box to write a command in on the phone.** The shell then sees no
  key until the end: no suggestions, no completion, no ⌃R.
- **A size fixed by the device that opened it**, which is unreadable on a
  phone, **or a terminal per device**, which cannot be followed from another.
- **Ending a terminal whenever its last view closes**, which loses running
  work, **or never**, which leaves idle shells behind.
- **Terminals outside a workspace, and agents typing into them.** Not
  rejected for good: each needs its own rules for who owns the prompt.
