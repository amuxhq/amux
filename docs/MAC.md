# Mac app

*For people building the Mac app: what it is today, how it is built and run,
and what it shares with the iPhone app.*

This is the Mac app written in Swift. The one that is released is written in
Rust ([DESKTOP_UI](DESKTOP_UI.md)); how the two are updated, packed and signed
is the same.

The Mac app is a client of the amux daemon on the Mac and nothing more. It
hosts no installation of its own: it installs amux when the Mac has none,
attaches to the daemon behind `<root>/amux.sock`, and from then on every
profile, sign-in and agent it shows is the daemon's. Quitting it, or deleting
it, leaves amux running.

The window shows the path every desktop client takes: install, attach, set
the Mac up, sign in, switch profiles, then the profile's agents and hosts.

## The main window

The main window is laid out like the developer tools it sits beside: a
dark **frame** holding the system's window buttons, a title row and a rail,
and on it one rounded **panel** that holds the app's columns — the sidebar,
the chat and, when open, the tool window — with a hairline between each.
The panel's corners are inset from the window's and run concentric with
them; the columns inside it are joined, not separate cards, which keeps the
window quiet. It is designed as a desktop app — menus, shortcuts, hover,
drag and drop, the person's own Finder and editor — not as the
phone's screens made larger.

The app draws its own title row; the system draws nothing there but the
window buttons. The window chrome makes the title bar 48 points, the row's
height, and centres the window buttons in it 17 points in, placing them again
whenever the system lays them out anew (a resize, a change of key window,
leaving full screen). Everything on the row is centred on their line, and the
panel starts under the row and sits a few points in from the window's right
and bottom edges. The row and the panel take the tool window's column from
the same sum of widths (`ColumnLayout`), so the short divider in the row
stands on the long one under it at any width. Three things the system offers are kept off on purpose (`MacWindowChrome`):

- **A toolbar**, even an empty one, though it is the only way the system
  makes a title bar taller: AppKit takes every press over a toolbar as the
  window's, so the row's buttons light up and do nothing, and on macOS 26 it
  lays its glass over the row.
- **The system's title**: the window is titled "amux", which the Window menu
  and Mission Control read, but the title is hidden and the title bar
  transparent, with no separator, so the system draws no title or band over
  the row.
- **The window's own move**: a movable window takes every press over its
  title bar as the start of a move, so the row's buttons would never see one.
  The window is not movable by its title bar; the row's empty parts are the
  frame's ground (`MacWindowGroundView`), which drags the window on a press
  and answers a double-click as System Settings says.

`TitleRowClicks` in the Mac tests holds these. One shape rule holds
across the window:
circles are live things and people (the window buttons, counts, the
profile picture, send and stop); rounded squares are places and things (the
panel, repository tiles, rows, tabs, chips, cards).

- **The title row**, on the frame, holds the sidebar toggle and back and
  forward through the agents opened (⌘[ and ⌘]) after the window buttons.
  Over the chat it is the chat's toolbar, a path to where the open agent
  is: its repository's tile and name, the agent that started it (a click
  opens it) when it has a parent, and its own name as the agent's menu
  (below) with its relatives added; then its branch, and its host when
  that is not this Mac. As the window narrows the repository's name goes
  first, then the host, then the branch, and the agent's name truncates
  last. Restart to Update shows as a blue pill when an update is ready. At
  the far right is the tool window's toggle (⌥⌘I), with the button that
  gives it the whole width beside it while it is open. What the agent has
  changed and is doing is the card's to say, not the row's. Each chat has
  its own tool window: shut until it is opened there, and as it was left
  when the person comes back. The window drags
  from the row's empty parts and the frame's, and a double-click there does
  what Desktop & Dock sets for a title bar (zoom, minimise or nothing).
- **The agent's menu** is one menu wherever it shows: on the agent's name
  in the title row, on a sidebar card's right-click, and as the menu bar's
  Agent menu. It opens the agent's folder in the chosen editor (⌘O) and
  shows it in Finder (⌥⌘R) when the folder is on this Mac, then pins, settles, renames and deletes it. Rename and Delete ask in the window,
  whichever menu they came from.
- **The tool window** opens on the tools the agent has (`ToolsPageView`), each
  with what it is for: Review, Files, Terminal and Browser.
  The last two say what they need where the agent's device offers none.
  Nothing opens until it is picked. Each tool opens in a tab, and every tab closes,
  Review's included; each page has one too.
- **At full width** (⇧⌥⌘I, or the button beside the toggle) the tool window
  takes the chat's room and the sidebar stays as it was. It is each chat's
  own (`Place.toolsWide`) and ends when the tool window shuts. It never
  hides a question: opening a chat whose agent waits on the person shows the
  chat, and if one starts waiting meanwhile nothing moves, but the needs-you
  mark stands beside the agent's name and brings the chat back.
- **Its tabs** stand on the title row over the tool column, in the order
  they opened (`Place.tabs`), each as wide as its title. The + comes
  straight after the last, as in a browser, and the toggle keeps the far
  right, since it belongs to the whole column. The + opens a new tab that
  lists the tools again and gives way to the one picked from it. The tab
  showing is raised as the sidebar's open row is, and every × stays in view,
  so no title moves under the pointer. Tabs that no longer fit narrow
  together, then scroll with the + in view. Closing the tab showing goes to
  the one after it, else the one before; closing the last shuts the window.
- **A tab lives until it is closed**, or its agent is settled or deleted and
  left. Going to another tab or another chat only changes what is drawn, so
  coming back shows the tab at once as it stood. What a tab shows belongs to
  its chat in the core, which keeps the chat open for as long as it has
  tabs. The review keeps its rows laid out and scrolled, the lines picked
  and the comment being written; a Files tab keeps its file, the reader's
  place in it and what its list is searched for; a page keeps its web view;
  a terminal keeps its last screen. Closing them with the pane that draws them opened
  the review anew, and dropped a comment half written, on every switch.
- **Each terminal has a tab**, called what its terminal is. It turns while a
  command runs and says the exit status of one that failed, behind another
  tab too. Terminal on the tools page, or ⌘T in one, starts a new one; its
  card there has a row for each of the workspace's terminals no tab shows,
  since a running command is something to go back to, not another tool. Only the
  one on screen is connected: a view open at the device takes part in the
  terminal's size and holds back word of a command that finished. Another
  shows the screen it was left with until it answers, dimmed if that takes
  more than a moment. Asking for a terminal (the tools page, its tab, the
  chat's card, or ⌃`, which goes to the one open last) gives it the
  keyboard; coming back to a chat left on it does not.
- **The rail** down the frame's left edge switches between surfaces:
  Agents and Devices today, with room for more. Its buttons are 36-point
  rounded squares; the open surface's sits on the hover fill. Its foot
  holds the usage button (below), Settings and the open profile's picture, whose menu signs in or out
  and switches profiles. A blue dot on Agents says an agent needs the
  person, and one on Devices that a device asks to pair or is new; the
  phones' tabs carry the same two. Agents had a count, which read as louder
  than the dot beside it and repeated what the list says. Hiding the sidebar leaves the rail.
- **The usage button** (⌘3) is a bar chart. Resting the pointer on it opens a
  popover with every account and window, and a click opens Usage. A ring that
  emptied as the account nearest its limit ran out was tried and dropped, as
  was one ring per provider: what is left is a glance away in the popover.
- **Usage** lists the accounts in the sidebar and shows everything, or one
  account, in the pane: the windows with their pace, the resets to redeem,
  and the activity with its chart and lists. A meter fills with what is
  left.
- **The agents sidebar** lists threads of work and which of them need the
  person. Its bar is search (Edit ▸ Find, ⌘F, which brings the sidebar
  back and switches to Agents first); under it, fixed over the list, the way
  to the New Agent page (⌘N), which reads "New agent" while nothing is
  written there and otherwise the message begun, marked Draft; then a
  card for each family's head in the runtime's order (pinned, needing the
  person, the rest), with no section headings: the order says it, pinned
  cards carry a pin, and the ones that need the person say so. The agents
  a head started, and the subagents Claude or Codex run for it, are not
  listed: the head stands for them, its last line saying what one of them
  asks when it needs the person, its card lit while one of them is open,
  and they are reached from its chat. A card is three lines. The first is
  where it works — the repository's tile and name, a pin when pinned — and
  at its end the mark of its state: a blue speech bubble when it needs the
  person, a tick when it finished with something they have not looked
  at and nothing of its is left running, red when it failed, a slash when
  its host cannot be reached, nothing for an agent at rest. The second is
  its name, bright only for the first two and for one that finished with a
  job still running; every other recedes a step. The third is what it is
  doing, asking, or why it stopped, and at rest what it last said, with the
  provider's glyph at the end. No card says how long: its tooltip does.
  A chat in front of the person, in the window in use, counts as looked at;
  one in a minimised window does not.
  Hovering a card shows pin and settle buttons; its right-click menu is the
  agent's menu. Delete asks in a sheet rather than a system dialog, because
  its words change once the agent's host has looked at the worktree: it
  says what goes in the phone's words (`DeleteWords`, from the runtime's
  delete warning), with a spinner while the host is checking. The agents
  at work, which are not news until they stop, are a line each under
  "Working 3" at the foot, over Settled, quieter than any card: fixed
  there, so finding one never takes scrolling past the rest, and scrolling
  on their own past a third of the sidebar. A click on the heading folds
  them, and they fold by themselves while a card (the trial, the phone) is
  over the foot, whose room the two share; the open one still shows. What a
  search finds is all in the list, in full.
  The settled agents sit behind one row anchored at the foot, which swaps
  the sidebar to them as a denser list of one-line rows. The same row then
  leads back ("‹ Agents"), so one spot goes there and back; Escape does too
  while the list has the keys (and only then, so an
  ask or a comment keeps its Escape). Search narrows the list through the
  runtime's filter: Return opens the first agent found and ends the search, the down arrow
  goes on into the list, and Escape clears the search and leaves it. The
  arrow keys move the selection, opening each agent while the keys stay
  with the list, so the chat they open leaves its composer alone; Return
  goes on to that chat and ends the search. Go ▸
  Next Agent and Previous Agent (⌥⌘↓, ⌥⌘↑) step through the same rows from
  anywhere, the sidebar shown or not. New Agent is the first of them, and a
  place Back and Forward go through as they do chats.
- **The devices sidebar** lists this Mac, then the machines the profile
  trusts, then the ones **Ready to pair**, all in the runtime's order
  ([CLIENT.md](CLIENT.md)), each as a card with its kind's tile, its name and
  how this Mac reaches it or where it was found. Ignored machines fold into
  one row at the foot, "Ignored 2", which opens to list each with Restore. A
  machine nobody has looked at yet carries a dot, and so does the rail's
  devices button until the list is opened in an active window; the rows keep
  theirs until the list is left, so a person sees which ones the dot was for.
  Picking one opens its page in the centre: one line of its
  reach, platform and amux version, which providers are signed in, when it
  was paired and last seen, its
  addresses (labelled, each copied from a button on hover), what being away
  or offline means for its agents, why the last try to reach it failed when
  one did. A coding tool it is not signed in to comes with the command that
  does it there, to copy, and a machine with neither Claude nor Codex says
  where to get them. A paired
  machine's page ends with New Agent on <name> and Unpair <name>…, and a card's right-click menu
  offers it too. Its sheet says what unpairing does, that the machine can no
  longer reach this Mac, offers to have the person's other devices forget it
  too, and stays up with the reason when it fails. A machine
  that already unpaired this Mac has nothing left to lose and is removed
  without asking. A device asking this Mac to pair stands at the top of the
  list as a card with the number and its answers, whichever profile it asks.
- **Add a device** is the centre with none picked, and behind the list's
  **+**: the QR code for a phone, then **Add over SSH** with the machines the
  daemon lists from the SSH config and Tailscale and a field for another
  ([PROTOCOL.md](PROTOCOL.md#over-ssh)). Add… opens a sheet with who it
  connects as, its name and what it is given; nothing is contacted before
  Add. The steps then take the page, worded once for every client
  (`app_core::Adding`), with what `ssh` asks answered in a field beneath them,
  and Stop. A step that failed says why beside Try Again. Once added, the
  machine's own page opens, with the one command to run there when amux
  cannot start by itself after a restart. A device asked to pair with nobody
  at it offers Add over SSH too, when it is one of the machines listed.
- **New Agent** is one page per profile, always there, drawn as the chat it
  is about to be: the composer stands where every chat has it, in the same
  column and with the same controls, and the empty space above asks "What
  should we build in **amux**?", naming the chosen folder in a heavier
  weight so it reads as the folder rather than the product. There is one
  draft at a time. What is written stays, through other chats and through
  quitting, until it is sent.
  Where the agent runs stands on a shelf tucked behind the composer's top
  edge: one chip for the folder and its device ("amux on This Mac"; the
  folder alone with a single device), since a folder only exists on a
  device, and New workspace as a switch (a git worktree on a new branch
  today). What stands in the way of starting, a device out of reach or a
  refusal in the host's words, is said just above the shelf.
  The chip opens the place picker (`PlacePickerView`): a search across the top,
  the devices down the left and folders beside them, at one fixed size. It
  opens on the folders agents started in lately on every device in reach,
  newest first; a device shows its own, as its repositories, its recent
  folders, then where the person's chats outside amux ran, with Add Repository… on
  this Mac. A search finds folders on every device, grouped by device, and
  a path no device lists can be used as typed on each device that could
  hold it. The folders of a device out of reach are shown but cannot be
  picked. The arrows, Return and Escape do what the pointer does, and a pin
  and a cross on each row under the pointer keep a folder among its device's
  repositories or take it off the list. Return takes a repository and opens
  any other folder, Tab looks inside either, and Browse starts from the
  device's home. What is offered is worked out once for every client, by each
  device's look through its files ([FILES.md](FILES.md)); `FolderWalk` holds
  where the person has got to in it. With a single device the column of devices is left out.
  Return starts the agent with the message as its first prompt and opens
  its chat at once ([Starting an agent](CLIENT.md#starting-an-agent)): the
  composer stays where it is while the shelf and the heading fade. The page is then empty for the next agent, on the same device and
  folder with the same agent, its model, effort and permission back to their
  defaults. With no folder chosen yet Return opens the place picker instead.
  A folder dragged from Finder onto the page is the folder, on this Mac.
  When the host refuses the start, the message is back on the page with why,
  and the person with it if they were in its chat. It never takes the place
  of something written since: it waits until that is sent or cleared.
  Files attach here as they do in a chat. There is no agent yet for them to
  belong to, so the page holds their bytes and the app stores them with the
  agent as it starts, then sends the message, even if the person has moved
  to another chat. If one cannot be stored the message is not sent without
  it: it waits in the new chat's composer, with the reason.
- **The chat** fills the centre down a 736-point reading column. The
  prompt is a bubble on the right; the answer is prose on the ground, not
  in a bubble. A finished turn reads answer first: the prompt, a person's steers,
  a "Worked for …" line, then the agent's final words, with the steps
  folded under the line; the line says how the turn ended, and a failure's
  words sit under the final words, or under the line when there are none. The fold is the shared feed's
  (docs/CLIENT.md), which every chat draws from its opening; the app draws
  the rows it is handed. Steps read quieter than the
  answer, on one grid of glyph, verb, subject and meta: the verb is
  secondary, the subject monospaced, and only the step at work is lit, with
  its time counting. One breathing dot says the agent is at work, and it
  stands in for a step's glyph (`LiveRow`), fading even under Reduce Motion,
  since a still dot would say nothing is happening: the step running, the thinking
  under way, or between steps the last one, so it moves down the steps as
  they come. A line of its own under the feed says what the agent is doing
  only where no row can: after the person's message or the agent's words,
  while it compacts, or while a subagent waits on the person. Every fold opens
  with one trailing chevron that turns as it opens; a turn with nothing
  folded under its line has none. Code blocks are set
  into the window, a shade darker, with their language and Copy on a quiet
  header; inline code is the monospaced face in the secondary ink (the
  prose's own in a quieter note), with no ground behind it (a chip behind it
  butts against the letters beside it and breaks where a span wraps). The feed fades out under
  the toolbar as it scrolls. Scrolled back, a round arrow over the foot of
  the feed returns to the newest row, and it reads **New activity** once
  rows have arrived meanwhile, as on the phone. Under the feed stands one
  thing at a time, but for an open ask, which stands over the composer until it is answered:
  the chat's ending once it ended, or the composer with the queue above it.
- **The card** (`ChatCard`, `ChatCardView`) floats at the top right of the
  chat with what would otherwise be found by asking: the branch and its
  base, or the folder's name outside Git; what has changed, which opens the
  review; and the agent that started this one. Under them a section shows
  only while it has something in it: the agent's tasks; its own background
  commands and watches, each with Stop, under any tool server that failed;
  its subagents still going; and, below a firmer rule, the terminals and
  previews the person opened. The agent's commands and the person's
  terminals are kept apart because only the first are the agent's to stop.
  Only what needs a look is marked (a subagent waiting, failed or out of
  reach), in the fleet list's icons, and running has no mark at all. Each
  heading folds its section, for every chat and across launches; a folded
  heading keeps its count and its most urgent mark, and the app never folds
  or unfolds one itself. A chat outside Git on another device has no card
  until it has a section, or the agent that started it, to show. A subagent
  Claude or Codex runs works in its parent's folder, so its card has that
  folder and no changes: they are its parent's to review.
  The card takes room from the column in order (`ChatColumn`): the column
  stays centred while both fit, slides left, then narrows with its composer,
  and at 560 points the card goes instead. `ChatPartView` works the column
  out once and gives it to the feed, the composer and what floats over them,
  so they slide together as the tools or the sidebar come and go. The feed
  never takes a column from its own width, which passes through every width
  on the way: the rule is not a straight line between two layouts, so the
  rows would stray from the composer. While the columns slide, the chat is
  given the width it ends at (`FeedColumn`), so its lines break once and then
  only move. The slide itself is the window's (`DeskScreenView`): opening or
  shutting the tools or the sidebar, or widening the tools, moves every column
  to its new place over a fifth of a second (another chat's tool window comes
  at once), stepped on the view's display link, each column laid
  out afresh at every step, since moving only its layer would leave what it
  holds where it ends with the edges passing over it. It runs under Reduce
  Motion too: it is a short move, and it shows where a pane came from.
- **The chosen editor** (`FolderApps`) is the app the card's button, ⌘O and
  the Files tab open things in: one picked from the editors on this Mac that
  open folders, remembered; before that the first found, or Finder. Editors
  are found by their bundle identifiers, since any app may claim to open a
  folder, and drawn with their own icons.
- **A message's attachments** stay where they were put among its words, as
  the same chips the composer draws (`AttachmentChip`): a file, a page's
  comments, a sent review. A picture of 16 MB or less is drawn there itself:
  as a thumbnail in the line where words go on after it, so "make this match
  that" still reads as a sentence, and larger, on a line of its own, where
  every picture in the message ends its line. A long
  paste is set into the bubble at its place, cut to its first eight lines,
  with Show all under it. A picture or a file opens in Quick Look. An
  agent's pictures are drawn where they stand in its answer. Selected words
  are copied, and quoted by Reply, with each chip as its name in brackets.
- **The ask card** says what kind of ask it is in a quiet header (a shield
  for a permission, a question mark for a question), shows what is asked
  in full — a command with its folder before it, as a shell prompt does —
  and puts the provider's answers in one right-aligned row, as a Mac dialog
  orders them: the refusals first and the first of them on Escape, the
  expected answer last, solid blue and on Return, each key shown on its
  answer, and the provider's other answers in a menu split off the
  expected one. Return and Escape answer only while no text field outside
  the card has the keys and the review's lines (which take both
  themselves) do not, so a search, a comment or a draft being typed never
  allows or refuses anything; each view tells the core when it takes or
  loses the keys (`FocusFollower`), so the core knows which has them. An ask
  never takes the keys from a message being written: the message box stays
  in sight under it, and what is typed goes on into the draft. Return and
  Escape answer once the person has turned to the ask, by Tab, an arrow or a
  click. They also answer with an empty draft, once three seconds have passed
  since the last letter and the ask has stood for half a second with no key
  pressed. The core decides this (`app-core/src/asks/rules.rs`), the same for
  every client with a keyboard. The arrows move the choice through a
  question's options, and Return sends the one chosen. A question's options
  are picked from the card, with Reply Instead where the agent takes a
  reply, and a note for an answer that takes one. An agent that takes the
  person's own words in place of any answer (`AskCard.reply_instead`, an
  ACP agent's) offers Reply Instead on every ask, a form's and a link's
  included.
- **Subagents** a turn started through Claude's or Codex's own tool fold to
  one line, "4 subagents", saying what they come to ("2 running · 1 waiting
  on you · 1 done", the waiting count in amber); a click on it unfolds the
  calls. Each call names its subagent with where that agent stands, read
  from its fleet row rather than the call, and a click on the call, or its
  arrow, opens that subagent's chat. Unfolding and opening are separate
  targets. The subagent's chat has no composer, since the provider lets only
  the parent's model talk to it: a bar says who runs it and offers Stop
  (⌘.), which stops the job running it.
- **The composer** is one rounded card that grows with the draft from two
  lines to twelve and then scrolls, keeping the caret in view; Return
  sends, Shift- or Option-Return starts a line at the caret, and ⌘. stops
  the turn. Attachments are chips among the words, put where the caret is or
  where they are dropped, so "make this one match that one" says which; each
  has an ✕, and they are selected, cut, copied, pasted and undone as the
  words are. A "/" draft
  lists the commands it matches over the field: the arrows move through
  them and Tab or Return picks one, so Return sends only with no list
  showing. A chat opened by arrowing through the sidebar leaves the keys
  in the list; any other gives them to the composer. Along its foot: the
  paperclip at the left (dropping files on the composer attaches them too,
  and so does ⌘V with files, a long run of words, or an image copied without
  words, such as a screenshot, taken as a PNG); at the right the
  model and effort, led by the provider's mark, opening the picker; the
  permission the agent works under (a shield in orange when it never
  asks); and the round send button — blue with a draft, and while the
  agent works with the draft empty, stop as a disc of the text's ink (white
  in dark), since stopping is ordinary rather than an alarm.
- **The picker** is one panel rather than a long menu, opening from the
  model chip: for a new agent the providers down its left, each saying
  when the chosen host has it signed out; the provider's models with what
  each is for, searchable once there are many; and the chosen model's
  efforts and the agent's modes on the right. A pick applies at once and
  the panel stays, so a model and its effort are chosen in one visit.
- **Review**, one of the tool window's tools, draws the shared review page
  (`ReviewPagePaneView`, [reviews](REVIEWS.md)): one snapshot of the agent's working tree, taken on its
  host, with the person's comments placed on their lines. Its bar switches
  between All changes and Since your last review once a round has been sent
  (with one view, it names what is compared, "Since main"), shows the
  counts and how many files are read, and its ⋯ menu goes to the next change
  or file, discards the drafts or starts the review over, the last two after
  asking. The page's banners sit above the files. Each file follows under a
  head that stays while it is read: it folds the file, names the function at
  the top of the page, opens the whole file in Files at the line being read,
  and has the tick that marks it read. Between changes a break says how many
  lines it hides and whose function they are in, and shows twenty more
  either way or the whole function; lines just shown are tinted for a
  moment. Comments sit where they are placed, a draft in the accent, a sent
  one with its round, an outdated one folded. Long lines wrap rather than
  being cut, hanging under their own indent; an added or removed line takes
  its tint across the numbers, and the words an edited line changed are
  marked more strongly. The line under the pointer has a plus that comments on
  it, or on all that is picked where it is part of that, and a file's head a
  button that comments on the file. A click picks a line;
  Shift-click or a drag takes in more, within one file, the list running
  under a pointer held at its top or bottom edge; the arrow keys move and
  Shift with them takes in more, and Return opens a comment on what is
  picked. Comments are saved on the agent's host as they are written, and
  the composer shows a review chip while drafts wait: the next send carries
  them, the chip opens the review, and its ✕ discards them after
  asking. At full width, where the composer is out of sight, a bar at the
  foot leads back to it. A review sent into the chat is a chip that opens that round as a
  sheet: its whole diff, from the round's base to its snapshot, every file
  open (a lockfile or generated file too), with the comments it sent on
  their lines; a message whose comments were edited before the agent took
  it closed no round, and its chip shows the text it sent. In a window too narrow for all three columns
  the tool window gives way to its narrowest, then the sidebar steps aside
  while it is open. Asked for in a window with no room for both, the sidebar
  has the chat's place until the person goes on to an agent, or presses
  Escape. The window's least width fits the rail and a readable
  chat, and the narrowest tool window while it is open, so without the
  tools the window takes half of a 13-inch screen. It first opens at
  1280×820, and keeps the columns' widths across launches. It is the app's
  one window: no New Window or tabs, and ⌘N reopens it when closed.
- **The review's map** (`ReviewMapPaneView`) lists the files by folder, in the
  page's order, each opening to the functions the change touches in it; its
  field, ⌘F, finds files, functions and changed lines. It is a column where
  the pane has 800 points or more, unless the person hid it, and narrower a
  list over the code that closes once something in it is picked or the press
  is elsewhere. The row lit is the file being read, which lists its functions
  once the page rests (`FollowedFile`): opening each file passed would move the
  list about and cost the scroll its frames. It stays on one the person picked
  until they scroll, since a short file near the end cannot reach the top.
- **The menu bar** carries what the window does: New Agent (⌘N); Close (⌘W),
  which closes the tool tab in sight as its own button does, and the window
  once there is none; Show or
  Hide Sidebar (⌃⌘S) and Tools (⌥⌘I), Expand Tools or Show Chat (⇧⌥⌘I),
  Agents (⌘1) and Devices (⌘2) in View;
  Larger Code, Smaller Code and Actual Size (⌘+, ⌘−, ⌘0; of the page, with one
  in front), Go to File… (⌘P)
  and the moves through a review there too;
  Find (⌘F) in Edit, which searches the review or the files showing, else the
  agents; Back and Forward (⌘[, ⌘]), Next and Previous Agent (⌥⌘↓, ⌥⌘↑) and
  Previous and Next Message (⌃⌘↑, ⌃⌘↓) in Go; the open agent's menu as Agent;
  and amux Help, which
  opens the guide at amux.sh/docs.

**Repository tiles** come from the runtime, the same on every client: the
repository's name is the last segment of its origin remote (else the
folder's name), its mark the first and last letters of that name, its
tint one of twelve picked by a hash of the remote, and its colour that
tint's entry in `REPOSITORY_COLOURS` (`crates/app-core/src/fleet/repository.rs`),
so every client draws a repository in the same colour from one table.
Checkouts of one
repository — worktrees, and the same repository on another machine — share
a tile because they share a remote; a fork has its own. Agents carry it on
their fleet card; folders a host lists for New Agent and setting up carry
it too, from the folder's checkout (`Folder.checkout`; outside Git, the
folder's path names it). The
Mac draws it as a small rounded square of its colour with the mark in
white.

**Colour** is neutral: true black for the panel and a step up for the
frame in dark, near-white columns on a light grey frame in light — no hue
in the ground, so colour is kept for meaning. What is lifted off the
ground (the composer, the ask, cards, menus) steps up in lightness; what
is set into it (code, a command) steps down. Text has four tiers of the
app's own (`Palette.nsText`, `nsTextSecondary`, `nsTextTertiary`,
`nsTextQuaternary`), named directly where text is drawn, each a colour that
follows light and dark rather than a fraction of whatever is set above it.
The answer's prose is a touch softer than the
text tier. The action expected (send, a pill such as Allow, a switch or
checkbox that is on) is drawn in the text's ink with the panel's ground on
it, as the tools beside this app draw theirs, so a button never borrows a
state's colour. One hue carries attention: blue is the person's turn — an
agent that needs them (a question and a permission told apart by their
glyphs), the rail's dots, focus, links, the update. An agent at work is
neutral, since work going on is not news; selection is neutral. Red is
failure only, orange a permission that never asks, and green and red
otherwise only in diffs. The tones are softened from full saturation so
they sit on near-black without glowing. A repository's tile is lettered
in white on one of twelve tints spread round the wheel, none of them a
state's, so identity never reads as state; the tile keeps its colour
wherever it is drawn, and a row at rest dims its words instead. A
provider's mark takes its own colour where the provider is chosen or
named, the sidebar's rows among them. The palette is `Palette` in `Chrome.swift`.

**Sizes** come from `Tokens.swift`: every text size is a step of `TextSize`
(`Faces.ui` and `Faces.mono`), every corner radius a `Radius`, and every shadow one of two
`Elevation`s. The frame's geometry (the rail, the gap, the bar height,
where the title row's buttons start), the columns' widths, the reading
column and a round control's size are in `Metrics`. Change how a kind of
text or surface reads there, not where it is drawn. The chat's composer
and the New Agent page share one frame, `ComposerFrameView`, with `RoundButtonView`
and `ChipLabelView` along its foot. Its field is `MessageTextView`, an
`NSTextView` whose chips are text attachments among its words, which knows
where a file was dropped and follows its caret when a line break is put in
for it. The words are the core's: each edit is sent to it with the
revision it was made on, and the field takes the core's words back only
when they differ from what it shows. A key restyles only the characters
whose markdown style changed, since restyling the whole message had every
key lay all of it out again.

**The faces** are Geist for words and JetBrains Mono for code, paths and
commands, both shipped with the app (`Faces.swift`, and `Resources/Fonts`
with their licences). Conversations are set at 15 points and the rows and
steps around them at 12 to 14, so the words being read are the largest on
the screen. JetBrains Mono's ligatures are off: `!=` and `->` in an agent's
code are the characters it wrote. Text takes a face only through `Faces`
(`ui`, `mono`, `code`), which falls back to the system's if a file is missing.

The icons are the app's own set (`AmuxIcon`, in `AmuxWords`, shared with
the iPhone), drawn from vector paths at any size and kept as template
images (`Icons` in `Chrome.swift`); a view shows one through `MacIconView`,
tinted in the text's colour. An icon beside words is set a little low
(`MacIconView`'s `optical`), halfway from the capitals' middle to the
lowercase middle, because centring puts it on the capitals and it reads
high beside lowercase words. An icon alone in a button is centred. The
providers' marks are drawn from paths too, in
`AmuxWords/ProviderMarks.swift`, shared with the iPhone and drawn from the
same path data on Android, with their licences in
`ProviderMarks-NOTICE.txt` beside it. Claude's is drawn in its terracotta
where the provider is being chosen or named (the picker, the model chip and
each agent's row in the sidebar) and in the text's colour elsewhere, and
OpenAI's for Codex. A mark is found by the provider's id, and an agent with
none is named in its mark's place. The built-in agents that speak ACP have
no mark here: none of Antigravity's, OpenCode's or Grok's owners grants one
to a client like this (the notice says why), and an agent a person added
gets its name, never a mark made up for it.

Where the window is — the part on the rail, the agent or device open,
whether the sidebar shows the settled agents, each chat's tool window and
whether it has the whole width, and the agents opened before and after the
one in view — is the core's. The storybook puts a story anywhere by handing
in the screen the core drew there.

The feed is AppKit, as the phone's is UIKit ([the iPhone app](IOS.md#the-transcript-list)):
`ChatFeedView`, an `NSScrollView` whose flipped document places a native cell
(`MacFeedCell`, in `NativeFeedCells.swift`, kept in a pool by kind) only for
the rows near the reader. A row is measured by the cell that draws it, once
per row content at the column's width, and kept; the stacking and the holding
of the reader's place are `FeedStack`, and whether the reader follows the
newest row is `FeedFollowing`, both in `AmuxFeed` and shared with the phone.
Only the reader's own wheel, trackpad, scroller or paging keys leave the
bottom; every move the list makes itself (keeping the bottom, holding a place
through a page landing above, the jump to the newest row) says nothing about
where the reader is. The items are only the rows that draw, so a folded
turn's steps cost a held row and nothing else. The app keeps the feeds of the
six chats opened lately (`Feeds`), and the chat keeps those feeds in the
window, hidden when not shown, so going back to a chat lays nothing out and
the reader's place is where they left it. The core closes a chat that is not
shown and opens it afresh when it comes back, so a kept feed takes the new
chat and measures again only the rows that read differently. A chat past
those six gets a new feed, which puts the reader back where the core says
they left it. The chat's view (`ChatPartView`) stays across chats, and its
composer's field is bound to each chat in turn rather than made anew
(`MessageFieldView`). A SwiftUI `LazyVStack` was the feed before: it re-laid
the window's whole stack on every switch, estimated every row above the
reader to place the bottom, and forgot the heights above the reader, so a
page landing there moved the reader to the new top and asked for no more.

**The message ruler** (`MessageRuler`) stands in the feed's left margin: a
7-point mark for each message the person sent, 8 points apart, over the whole
chat and not only what is loaded (`ChatDelta.marks`; docs/WIRE.md, "Where the
person's messages are"). Exactly one is lit, longer and brighter: the message
being read, or the one under the pointer. Its neighbours stay as they are.
The feed owns the ruler and tells it the marks and the message read in the
pass that places the rows, so the two are drawn in one frame. It is layers in
one view over the feed, which takes the pointer only in the 32-point margin
beside its marks, where the nearest one is picked, and leaves the rest of the
feed its clicks and wheel. Fewer than three messages draw none; past 63 the
ruler is the stretch around the message read, fading at an end with more
past it, and the wheel turns it under the pointer. The card beside a mark
reads its message as the pointer comes near, and the loaded ones anew each
time, since an answer may have come. Which message is being read is the
core's: the feed tells it, with every move, the row at the line where a
message gone to lands and how far below that line it starts.

Going to a message is the core's: with its row held, it hands the feed a
jump; without, it pages the chat down to it first. The feed stands the bubble 64 points from the top, gliding when it is
within 1,300 points and cutting otherwise or under Reduce Motion, measures
the rows it passes as it goes, and brightens the bubble. The message gone to
stays the one read until the reader moves the list or rows arrive under a
reader who follows: near the end of a chat it cannot reach the top of the
view, and steps of ⌃⌘↑ taken faster than the list moves each count from the
last. Part way down an answer, the first step up is to its own question, and
the step down from the last message is to the end of its answer. A reader who
moves the list, sends, or goes to the newest row gives up a message not here
yet, and follows again if they did when they asked.
VoiceOver finds the marks as a list, each a button named by its message.

The feed reads a chat through `ChatSurface`, which `CoreChat` answers from
the chat's part of the core's screen, so a cell that reads one row redraws
when that row moves.

## Files

The Files tab looks through the folder an agent works in ([FILES.md](FILES.md)),
and a device's page looks through the device's own files with the same pane
(`FilesPane`). Every tab of an agent shares the core's files of that agent,
so a folder open in one's tree is open in the others'. What can be done
there depends on whose files they are and comes as the core's offers: lines
go into an agent's message, a changed file leads to its review, a file on
this Mac opens in the chosen editor and shows in Finder, another device's is
saved as a copy, and folders start an agent where the core offers it.
Searching an open file finds its matches off the main thread in
the file the core holds, and steps between them in the view.

With no file picked the folders fill the pane. With one they have a column of
their own in a pane of 760 points or more, unless the person hid it, and float
over the file otherwise. The folders, what a search finds and the review's map
are one AppKit list, `DrawnListView`: a table view of one column whose rows
are reused and draw themselves, so only the rows showing exist. A tree can be
thousands of rows, and is laid out again with each letter typed. ⌘P opens the
search over the window for the open chat's files (`FilesSearchView`); Return opens
what it finds in the Files tab, and with ⌘ in a tab of its own.

A file the agent named has a dotted underline in the chat, and opens on the
line it named. Code is one text view, so a selection runs across lines, and
`NumberedLines` draws the numbers and the bars beside changed lines; pressing
the numbers picks lines. A text file with no editor chosen opens in its own
app if that app edits text, and in the Mac's text editor if not, since a
script's own app may be a terminal that would run it.

**Code is one size** in Files, Review and terminals (`CodeSize`), kept in the
app's defaults. It is not the system's text size, which chat, lists and
controls follow. In a browser tab the same keys zoom the page.

## Setting up

A profile whose setting up has steps still needed opens on them, in the order
the daemon keeps and the terminal shows, at the first one not done; a launch
part way through resumes there. Every step a screen shows is answered `shown`,
and Escape or Not Now skips it. The window is 960 by 580 while it shows: the
step's words and choices on the left, with Not Now, four dots for where the
run is and the step's own action along the foot, and on the right one line
drawing (`SetupDrawingView`) that builds across the steps: the Mac with an agent
at work, the phone arriving and linking, the relay when signing in, the
folders fanning in. The Mac's screen runs as a chat does: a prompt, steps
landing under a dot that is always on the newest, a short reply, and the next
prompt. Once a phone is linked, a step now and then waits on the person: the
question travels to the phone, through the relay's padlock where that is the
way, a tap answers it, and the agent carries on. Every frame is read from the
time alone (`AgentAtWork`), so any moment of it can be drawn, and it holds
still under Reduce Motion. Setting up ends on the agent list; the first agent is
home's business, not a step.

| Screen | What it does |
| --- | --- |
| Welcome to amux | The Mac's name, with Rename… to change it in place; Claude Code and Codex, each signed in, not signed in, or not installed with Install… opening where to get it; and "Send a report automatically when something goes wrong", unticked, with one line on usage counts under it. Get Started applies the choice. |
| Connect your phone | A QR code the app draws for an invitation's link, which carries the Mac's name, beside "Scan with your phone’s camera." and, for a phone that has amux already, to tap Pair on it there. A phone that asks instead takes the code's place with its number, They Match and Not Now; one that scanned is named while its person confirms. "Phone can’t find this Mac?" opens help: the same Wi-Fi, guest and office networks, a VPN, and Pair Through My Account, which it says needs Pro. The code lasts as long as the screen holds its call, so leaving the screen or quitting ends it. Once paired, "Paired with <phone>" and Continue. |
| Pair through your account | Signing in first, when needed, then what the phone does: sign in to the same account and tap Pair on the Mac under Devices, which shows its number here. When the Mac shares a Tailscale network with the phone, a QR code that dials it directly too. Signing in first makes this the order: Welcome, sign in, then the phone. |
| Keep <Mac> ready | "Paired with <phone>" once a phone paired, then start at login and keep awake, both ticked, applied on Continue. |
| Reach it from anywhere | Says the step is optional, that a phone on this network connects without an account, and that anywhere else goes through the relay, with Pro. Sign In… runs `WebSignIn`; the browser's approval page only confirms the sign-in. "Sign in <phone> too" is ticked when the phone just paired is signed out, and after the sign-in the Mac offers it the account. When a paired machine offers its account instead, the screen shows that account, with Continue to use it and Use Another Account for the browser sign-in. On a Mac already signed in, the step shows only after pairing a phone that is signed out, as "Sign in <phone> too". |
| Where should agents work? | The repositories the person's agents ran in lately, outside amux, each with a checkbox, and a drop zone for folders, with Choose… for the open panel. Under them, when chats started outside amux were found, "Bring in 7 recent chats", ticked: those from the last 30 days in the repositories ticked, the ten newest at most, counted again as repositories are ticked and unticked. They come in as sleeping agents, each on a copy of its chat and woken by a message. |

Steps left skipped show as "Finish Setting Up (n)" above the agent list,
which walks them again or, dismissed, stops offering them. What is left to
offer is a card at the foot of the agent list (`OfferCardView`), one at a time, so
it is in view whatever is open: "Start one from <phone>" until an agent has
been started from the phone; then, once an agent has finished a turn on a
Free account that has never subscribed, "Take your agents with you", whose Try
Pro Free for 7 Days opens the account service's offer page. The account
service says how long a trial the account can start. The trial takes the
phone's place once it is offered, so leaving the phone's card alone never
keeps it away. A picture on the card shows what it gives, and goes in a short
window. Each card's × puts it away for good. The first agent a
phone starts here opens with "Started from <phone>".

## When the app crashed

Opened after a crash, the window asks whether to send a report of it: Send,
Always Send, which also turns automatic reports on, or Don't Send
(`app-core`'s crashes feature; the words are `CrashWords`, in `AmuxWords`). It does not ask when automatic reports are on,
since the report has gone ([reading a crash](DEBUGGING.md#reading-a-crash)).

## Settings

Settings (⌘,) holds the Mac's name, start at login (on an install with a
supervisor), keep awake, the repository list, usage counts, automatic reports
and the account. Every change is applied at once, through `UpdateSettings`,
or for the repository list through `PinFolder`, read back from the
settings, which list every pin the config holds (a folder since removed
too), so `amux config` and the terminal see it as soon as it is made. It is drawn
on the main window's grouped cards, as the host page is, rather than as a
system form: each setting is a title over a quiet note with its control at
the right, and a repository is removed from a button on its line under the
pointer.

## What it shares

The app decides nothing about what it shows. The desktop core
(`crates/app-desk`, over the apps' core `crates/app-core`) holds every
screen: what the window shows, each chat, page and tool, what each button
offers and why it cannot be pressed when it cannot. The Mac draws that
screen, reports what only it can know (a press, the window's size, where the
keys are, the time zone, the app coming to the front) and carries out what
the core asks of it (open a link, read a file, post a notification, quit).

- `Desk` (`AmuxMirror/Sources/AmuxDesk`) runs the core through the bridge.
  What the person does steps it on the main thread, and the change is
  drawn in the same turn; what the daemon says steps it on a thread of its
  own, and the main thread takes what changed once however much there is.
- `DeskMirror` (`AmuxMirror`) keeps the core's screen as observable parts,
  so a view that reads one part (the tool window, one chat's composer)
  redraws only when that part changes. The screens in `AmuxMacScreens` read
  the mirror and press the offers it holds through `DeskDoing`; a button
  drawn from an offer is gone when the offer is hidden and dimmed, with its
  reason as its tooltip, when it is disabled.
- `MacPlatform` is what the core may ask of the Mac. It reads files and
  keeps the core's own small files off the main thread, and hands their
  bytes back.
- The bridge's `install` request makes sure amux is installed and
  answering. It returns at once when the daemon answers, starts an
  installed amux that is stopped, and otherwise downloads the stable
  channel's build, checks it against the signed manifest, and starts it.
  The app carries no amux of its own: a Mac app has no step that runs on
  install, so its first launch is that step, and the build it fetches is
  the one the supervisor would move a carried copy to anyway. It adds no
  login item: whether amux starts at login is the `start_at_login`
  setting, which the person chooses.
- Signing in is the daemon's: the app opens the approval page the core
  names in the person's default browser and shows the code beside a
  Cancel until the person approves. The daemon keeps the session; the app
  never holds a token.
- The bridge's `checkForUpdate` request looks for a newer version of the
  app itself ([Updates](#updates)).
- Code colouring: chat code blocks and edit cards take their runs from the
  shared view, as the phone's do (`CodeHighlighting` in `AmuxWords`), drawn
  in the palette's `syntax` colours. `just mac test` holds every syntax
  colour to 4.5:1 on the code well and under an edit's green and red, in
  light and dark, with the phone's checking code (`SyntaxContrast`).

Screens, navigation and layout are the desktop's own; nothing from
`AmuxDesign`, `AmuxFeatures` or `AmuxShell` is linked. The words are shared:
rows and chats say what the phone says through `AmuxWords`.

The app is AppKit throughout, built in code. Its entry point
(`Mac/Sources/AmuxMacApp.swift`) installs the menu bar (`MenuBar`, every item
one the core offers) and opens the main window (`MainWindowController`), and
Settings (`SettingsWindowController`) when asked. The main window's content is
`AppRootView`: amux being installed or reached (`LaunchScreenView`), then the
window the core draws (`DeskWindowView`), which shows setting up while that is
under way and otherwise `DeskScreenView` (`AmuxMacScreens/Desk/DeskScreen.swift`):
the rail, the title row, and the list, the middle and the tools placed by
hand in `layout()` from one sum of widths (`ColumnLayout`), with what stands
over everything (alerts and sheets the core asks for) above them.

## Writing a screen

Every view in `AmuxMacScreens` has the same shape, the iPhone's in AppKit:

- **Build once, then apply.** A view is a `MacView` (or a controller, a
  `MacViewController`): flipped, so it lays out from the top left as the
  phone does, and layer-backed. It makes its subviews once, in `init` (a
  controller in `viewDidLoad`), and sets what they show in
  `updateProperties()`. The values read there (the mirror's `Parts`,
  `MacEnvironment`) are tracked, and a change to any of them runs
  `updateProperties()` again at the next layout or the next turn of the main
  loop, whichever comes first, once however many changed. AppKit has no such
  pass of its own that works alike in the app's windows and in a test run
  without a screen, so `MacView` drives it with `ObservationCycle`
  (`AmuxMirror`); it runs while the view is in a window. Because it runs again for any change to what it read, it sets
  values idempotently and keeps the views it made. A change between light
  and dark calls `applyAppearance()`, for the `CGColor`s layers hold, which
  `resolvedCGColor(_:)` resolves against the view's appearance.
- **An action is an intent.** A click, a key or a menu item tells the core
  through `DeskDoing` (`press(_:)` for an offer, `send(_:)` otherwise) and
  does not change what the core decides itself; what follows comes back
  through the mirror. A sheet or an alert stands while the core has one to show
  (`SheetSlot`, `AlertSlot` in `AppKit/Presenting.swift`), and goes when it
  no longer does.
- **Offers decide controls.** A control drawn from an offer is gone when the
  offer is hidden and dimmed, with its reason as its tooltip, when it is
  disabled; `DeskDoing.menuItem(_:offer:)` builds a menu item the same way.
- **Build from the primitives** in `AmuxMacScreens/AppKit/` and
  `Chrome.swift`: `MacLabel` (a `TextSize` in the bundled faces and a
  palette colour), `MacButton` (hover and press fills, a VoiceOver name and a
  tooltip; `onClick(owner:)` holds its owner weakly), `MacBarButton` and
  `MacPillButton`, `MacMenuButton` (pops an `NSMenu` built when it is
  pressed), `MacIconView`, `MacVStackView` / `MacHStackView`,
  `MacSurfaceView` and `MacHairlineView`, `MacWindowChrome` and
  `MacWindowGroundView` for the frame, the colours in `Palette`, and the
  sizes in `Tokens.swift` and `Metrics`. Motion the app steps itself frame by
  frame uses `TimingCurve`.
- **Open nothing directly.** Every opening outside the app, a web page, a
  file or folder in another app, a file shown in Finder, goes through
  `Outside.current` (`AppKit/Outside.swift`). It is `.nowhere` until the
  app's `main` sets `.system`, so the tests, the storybook and the benches,
  which press every button on the screens they draw, never open a page or an
  app on the machine they run on.
- **Lists** are drawn from the core's rows and keep their row views by id:
  the sidebar's rows are views in a stack, updated in place and reordered
  only when the order changes; a list that can run to thousands of rows (the
  folders, a search, the review's map) is `DrawnListView`, a table view whose
  rows draw themselves.

`apps/apple/Tools/feature-lint.sh` (`just ios lint`, which covers the Mac's
sources too) refuses SwiftUI and its bridges (`import SwiftUI`, the hosting
views, the representables) anywhere under `apps/apple`. The rules against
spinners and table views are the iPhone screens' only: the Mac keeps its
small spinners where a wait is shown, and a table view is how its long lists
reuse rows. The Mac's copy is not yet checked against the string catalogue.

A screen, from the title row
(`apps/apple/Packages/AmuxMacScreens/Sources/AmuxMacScreens/Desk/DeskScreen.swift`,
trimmed): its buttons are made once and press the core's offers, and
`updateProperties()` sets their glyphs, tooltips and whether they can be
pressed from the frame.

```swift
// In init: built once.
let menu = { mirror.frame.menu }
sidebarButton.onClick = { desk.press(menu().sidebar) }
backButton.onClick = { desk.press(menu().back) }

// Run again whenever what it read changes.
override func updateProperties() {
    super.updateProperties()
    let frame = mirror.frame
    let menu = frame.menu
    let open = frame.sidebar.on
    sidebarButton.symbol = open ? .panelLeftClose : .panelLeftOpen
    sidebarButton.helpText = open ? "Hide sidebar (⌃⌘S)" : "Show sidebar (⌃⌘S)"
    backButton.helpText = menu.back.why.map(ChatWords.why) ?? "Back (⌘[)"
    backButton.isEnabled = menu.back.ready != nil
}
```

A list, from the agents sidebar
(`apps/apple/Packages/AmuxMacScreens/Sources/AmuxMacScreens/Desk/DeskSidebar.swift`,
trimmed): each agent's row is kept by its key and updated in place, its click
presses the row's offer, and the stack is rebuilt only when the order moved.

```swift
for agentRow in rows {
    let id = agentRow.row.card.agent
    let view: FleetRowView
    if let existing = cache[id] {
        existing.update(row: agentRow.row, now: now, selected: side.lit == id, quick: quick(agentRow.menu), shape: shape)
        view = existing
    } else {
        view = FleetRowView(row: agentRow.row, now: now, selected: side.lit == id, quick: quick(agentRow.menu), shape: shape)
        cache[id] = view
    }
    let menu = agentRow.menu
    view.onSelect = { [weak self] in self?.desk.press(menu.open) }
    ordered.append(view)
}
if stack.arrangedSubviews != ordered {
    // put `ordered` in the stack
}
```

## Building and running

```sh
just mac build   # the tree's own amux (`just build`), and the app with the bridge for this Mac
just mac dev     # build, run the app on the amux installed on this Mac
just mac run     # build, start this checkout's daemon, run the app on it
```

Only a release is "Amux". Any other build is an app of its own, "amux dev"
(`sh.amux.desktop.dev`), with the mark on a white tile and its own window
places and settings, so it runs beside the installed app.

`just mac dev` is the quick way to try a change to the app: it shows your own
profiles and agents, and what you do in it is done to them. The installed
daemon is a released build, so a change to the daemon, or to what the app and
the daemon say to each other, needs `just mac run`, whose daemon is the
checkout's and starts empty.

Buck2 builds the app (`AmuxMac` in `apps/apple/BUCK`, with the iPhone
app's rules; [the iPhone app](IOS.md#builds) says how they work), linking
the bridge built for this Mac, and `just mac build` copies it to
`target/mac/Debug/Amux.app`. There is no Xcode project. The app is built for Apple silicon,
macOS 26, with the hardened runtime and without the sandbox: it reaches amux's
sockets under `~/.amux` and installs amux into `~/.amux/bin`. Development
builds are signed ad hoc and carry the checkout's debug `amux`; release
builds carry none ([Releases](#releases)).

```sh
just mac test    # the app's tests, with no window on screen
```

`just mac test` compiles the app's sources without its entry point: one test
walks setting up against a scratch daemon of its own (reading the pairing QR
code back as the daemon's link) and checks it writes no login item, and one
holds the storybook to its list. It is a Buck2 test, which builds the amux
and fake provider binaries the walk starts, and a passing run is cached.

`AMUX_CONFIG` names the installation the app attaches to, as it does for every
amux command, so in a worktree `just mac run` attaches to that tree's daemon.
With it set the app installs and starts nothing: such an installation runs its
own build, and the installed amux started on its root, or a login item
rewritten for it, would take the person's real installation's place.
`AMUX_CLOUD` points its sign-in at another account service. The app logs what
it installed, attached and listed under the `sh.amux.desktop` subsystem:

```sh
log show --predicate 'subsystem == "sh.amux.desktop"' --last 5m
```

## A device asking while nobody looks

The daemon does the pairing, with the app open or not, and the app is where a
person sees the question. With no window of the app's in front, it posts a
notification when a device asks any of this Mac's profiles: "laptop wants to
pair. Check that laptop shows 482 913.", naming the profile when it is not the
one on screen. There is no button to pair, because the number has to be
checked; clicking opens the question, in the profile asked, or the device's
page once the ask is over. It goes when the ask ends or somebody says yes
anywhere. macOS asks whether amux may notify right after the first phone pairs.

With the app quit, the daemon has macOS open it
(`crates/amux/src/mac_app.rs`), in the background and with
`AMUX_OPENED_FOR_ASK` set. The app then shows no window, posts the
notification, and quits when nobody is waiting any more, unless the person
opened it meanwhile. Four things about that opening:

- The app's delegate opens no window when `AMUX_OPENED_FOR_ASK` is set.
  That cannot stop macOS putting back the windows of an app that last ended
  without quitting, so it is opened fresh (`open -F`).
- After such a launch macOS's own reopening, a click in the Dock, makes no
  window, so the app makes it.
- An app already running is not opened again: that would bring back a window
  the person closed. It hears of the ask over its own stream.
- Only the installed `~/.amux/bin/amux` running the default installation opens
  the app, as the app opens that installation. Nothing else is ever opened,
  another maker's client included.

`just mac ask-launch` checks the opening on the real app against two daemons of
its own. It opens the app hidden, so only a Dock icon comes and goes.

## Storybook

The storybook is the app's whole screens by name, each drawn from values with
inert actions. It links `AmuxMacScreens` and the generated values, with the
highlighter that comes with them, and not the Rust bridge, so a change builds
in seconds and it cannot reach anyone's amux.

```sh
just mac storybook                         # the viewer, rebuilding on save
just mac storybook --story fleet.busy      # open on one
just mac storybook capture --out DIR [--only fleet.]
```

The viewer is two windows: the stage, styled as the app's own window so its
title bar, toolbar and glass are the real ones, and a panel that picks the
story, appearance and window size. ⌘[ and ⌘] step through the stories, ⌘T
cycles the appearance and ⌘S the size; click another app to see a window that
is not active. It opens where it was left. Saving a screen rebuilds it and
reopens the same story behind whatever you are working in; a failed build
leaves the last one up, says why on the panel and keeps its log in
`target/mac/storybook/build.log`. Quitting either end stops the other.

`capture` draws every story at each window size in dark and light as PNG
files, with an `index.md`, without putting anything on the desktop, so an
agent can look at a screen while somebody works at the Mac. Each story's
window is real but sits past the edge of every display, and the window server
photographs it. Drawing a view into a bitmap would not do: that leaves glass
and sidebars blank. A sheet's story is drawn alone, without a window around
it, at one size, and so is a story with a size of its own, which shows how a
screen is laid out at one width. A story may say where to press once it
is drawn, for what a screen shows only then. The window is drawn as the one
in front, its buttons and selection in colour, though it never takes the
keyboard. A capture fails when a story's window comes out empty.

Every screen past amux's own launch is the core's, so its stories are not
built by hand: `crates/desk-stories` runs the core in front of devices held
in memory as the storybook builds, does what the story says to them, and
writes each screen as the bytes the bridge would hand the app. The storybook
reads them into the same mirror the app keeps (`AmuxDeskScreens`), still
without linking the bridge, and draws them with the window's own views.

The stories are `Packages/AmuxMacScreens/Sources/AmuxMacStories/Stories.swift`.
The list of stories is `tests/stories.json`, shared with the terminal and the
phone: a story drawn on the Mac names `mac` among its clients, and a test fails
when the catalogue and the list differ. No picture is compared while the
screens are still being designed.

Pictures for the README, a website or a store come from the app itself on the
launch scene's agents, not from the storybook:
[`marketing/README.md`](../marketing/README.md).

## Updates

The app updates itself, apart from amux, which its supervisor updates, from
the same release. At launch and every hour it reads amux's manifest,
`<channel>.json` under the installation's `releases_url`, for the
installation's channel, and takes its entry
`aarch64-apple-darwin/amux-mac`, naming the zipped app; the check is the
installer's (`installer::update`), so the manifest's signature and the
zip's size and hash are checked by the same code that checks an amux
download. It ignores a staged rollout's percentage, which only gates the
daemons. It looks
before installing or attaching to amux, so an app that cannot reach the
amux it finds can still fetch the version that can.

A newer version is downloaded and unpacked into
`~/Library/Application Support/sh.amux.desktop/Updates/<version>/Amux.app`,
its `ready` file holding the zip's digest, so a version staged from
another feed is fetched again rather than swapped in, and the window shows a
quiet "Restart to Complete Update". Quitting the app
any way puts the staged app in place of the running one
(`FileManager.replaceItemAt`); the button quits and opens the new one once
this one has exited, on the profile and chat this one had open, which the core
keeps as `desk/resume` and reads once. The chat opens once the profile knows
its agent, a family's member as well as a head; the first key, click or
scroll before then drops it, so a chat arriving late never pulls someone off
what they started.

The app also restarts by itself once it has spent ten minutes behind other
apps or a locked screen without a key, click or scroll (the core's `Updates`):
never under someone with it in front of them. The ten minutes count from
the later of the last touch and the app going behind or the screen locking,
so someone who read a chat untouched for a long while and then switched
away still gets the full wait. Opened from
the background, the new app opens with `open -g` and stays behind. The
composer's draft is amux's and survives, and the core keeps the New Agent
page's on this Mac: the message, its files and where it was to start, saved
half a second after a change and as the app quits, under `new-agent` in
`~/Library/Application Support/sh.amux.desktop/Kept`, or in `mac-kept` beside
the config `AMUX_CONFIG` names. Nothing is kept once it is sent or cleared. What else was half typed is let go. An app that cannot replace its own bundle (run from its
disk image, or moved by Gatekeeper's App Translocation) does not look.

A build trusts the keys compiled into its bridge. A release build trusts the
release keys; a development build trusts none, so it finds no update, and a
test of the updater builds the bridge with `AMUX_RELEASE_KEY_FINGERPRINTS` naming
the test key and serves a feed on loopback.

## Releases

The app is released with amux, under amux's version and tag
(`just amux release`, [RELEASE](RELEASE.md#amux-and-the-mac-app)); CI's
nightlies carry it too ([RELEASE](RELEASE.md#nightly-builds)). Buck2 builds
the Release app (`//build/platforms:macos-shipping-release`) at version
0.0.0, with the shipping bridge automatically embedding the committed keys
(`build/release.bzl`), signed ad hoc. The release writes its version into a
copy's `Info.plist`, as both `CFBundleShortVersionString` and
`CFBundleVersion`, since no store keeps a ledger of its builds, and signs
the copy with Developer ID by `codesign` under the hardened runtime: the
build's cache never depends on a version, and the digest of the app as
built tells a nightly whether it changed (`crates/xtask/src/mac.rs`). That
one signed app is packed two ways:

- `Amux-<version>.zip`: the update, which an installed app downloads
  itself. Nothing marks that download for Gatekeeper.
- `Amux-<version>.dmg`: the install, the app beside a link to Applications
  to drag it onto. It is what a browser downloads, so it is notarized and
  stapled, which covers the app inside and so the zip's copy too.
  `--no-notarize` skips that, and such a disk image needs "Open Anyway"
  once, so a stable deploy refuses it. A nightly makes none: it reaches a
  Mac only through an app already installed.

The tag's message records both digests, and the deploy refuses a file on the
GitHub Release that is not the one that was built. A stable deploy
publishes the disk image as `Amux.dmg` beside the manifest, so
`https://amux.sh/releases/Amux.dmg` is always the current one.

## Not yet

- A host's fingerprint on its page.
- The app's copy in the string catalogue.
