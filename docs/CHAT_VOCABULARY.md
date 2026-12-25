# Chat vocabulary

*For developers changing an interpreter, a view, or how either client draws a chat.*

This page is the client contract: everything Claude and Codex can tell amux, sorted into one set of rows, asks
and session facts that the terminal client and the iPhone app both draw. It says where each kind of fact goes,
what each row and ask carries, how the agent kinds differ, and what the interpreters and views must cover.

The agent kinds are named by their `wire::Kind`: `claude` (Claude Code run headless over stream-JSON) and
`codex` (Codex over its app-server protocol). [INTERPRETERS.md](INTERPRETERS.md) covers how each one's native
events become items.

A third kind, `acp`, runs any agent that speaks the Agent Client Protocol (Antigravity, OpenCode, Grok, or one a
person adds). Its interpreter's availability for every row is the `acp` column of
[`vocabulary.toml`](../crates/interpret/tests/vocabulary.toml), held by the same coverage test. Its items are drawn
with the same rows and asks as the other kinds; [ACP agents](#acp-agents) says how each maps, and the tables
below keep to the two kinds they compare.

The pictures on this page are the terminal client's own renderings of each component, drawn from authored view
values at 100 columns. The phone draws the same facts in its own idiom; neither is a pixel spec for the other.

## A client draws each fact in at most one of five places

The rule is a question about the person, not about the protocol. It binds what a client draws, not what the journal
holds: the journal may keep more than any client draws. A record kept but never drawn earns its place by being
durable, keyed like any other item, and useful to the daemon or to a later reader, such as a debug report or a
future client.

| Place | The question | What it is in the system | How clients read it |
|---|---|---|---|
| **Chat row** | Would you scroll back to find it? | An item in the agent's journal: a reply, an edit, a command, a decision. It stays in history. | `app_core::feed`, one row per item that draws |
| **Activity line** | Does it only matter while it is happening? | Derived from the newest items and the snapshot's phase by `SessionState::activity`, timed by the renderer against item timestamps. Replaced as the agent moves on; never a row. | `app_core::composer(state).activity` |
| **Ask** | Does it need your decision? | An entry in the snapshot's ask list, opened and closed only by provider facts. It takes over the composer; once settled it leaves a decision in the chat. | `app_core::ask_card` |
| **Session fact** | Does it describe the session rather than an event? | The snapshot's fields: what every kind says the same way in its envelope (model, effort, permission, mode, sign-in, background processes, context, tool servers) and the rest in its per-kind body (tasks, usage). Always the latest value. | `app_core::overview`, `app_core::sign_in`, `app_core::settings` |
| **Hidden** | None of the above? | Plumbing, kept in the interpreter's facts ring for debug reports, or a journal record no client draws. An item that belongs to the overview or the activity line maps to `RowKind::Hidden`. A failure can promote a fact to a notice row. | never drawn |

Placement is decided once, by the interpreter inside each agent process, and stored: the item kind, the
snapshot's asks and session facts are what every client, every replica and the store see. The phone and the
terminal cannot disagree about where something goes because neither decides. A provider event this build cannot
read still shows, as an `Unrecognized` row, so a gap is visible rather than silent.

## Chat rows

Each row in the tables below is one entry of the catalogue in
[`crates/interpret/tests/vocabulary.toml`](../crates/interpret/tests/vocabulary.toml), numbered C1 to C31 there.
The availability columns give each kind's mark: **full** (the provider reports everything the row shows),
**partial** (it reports part of it), **none** (it cannot report it) and **n/a** (the row does not apply). The row
kind is the [`app_core::RowKind`](../crates/app-core/src/feed/rows.rs) variant the view emits.

### Conversation

| Item | Row kind | How it is drawn | claude | codex |
|---|---|---|---|---|
| Your message | `Prompt { text, steered }` | Your text, images and files as chips. Sent while a turn runs, it waits under the composer as a queued row with withdraw and send-now; send-now steers it into the running turn, and it reads "steered" until its reflection lands. | full | full |
| Agent reply | `Prose { text, streaming, working_note }` | Markdown prose. Streams where the provider streams; Codex marks working notes apart from the final answer. | full | full |
| Thinking | `Thinking { text, open, duration_ms }` | A quiet "Thought for 8s" row that opens to the text when there is text. | full | full: summary and full text |
| Message between agents | `AgentMessage { from, kind, text, to, sent, rejection }` | Sender and first line, opening to the body; a sent message shows its recipient and how the send went. | full | full |

![Chat prose rows in the terminal: a finished reply with markdown, a reply still streaming, a working note, and a row flagged for attention.](figures/vocabulary/row_prose.light.png)

![Messages between agents: one received, a child's finished report, one sent and delivered, and one the recipient refused.](figures/vocabulary/row_agent_message.light.png)

### Work

| Item | Row kind | How it is drawn | claude | codex |
|---|---|---|---|---|
| Exploring | `Explore { verb, subject, state, result }` | Reads, searches, listings, fetches and web searches; each is a step of its run and folds with it. `result` is why it failed or what a search, listing or fetch found, in the provider's words; a read's result is the file, which the row does not carry. A file in the agent's folder is named from it. Codex's opened page reads as a fetch of its address, a find within a page as a search for its words. | full | partial: web search is its own item; reads and searches are shell commands Codex labels |
| Command | `Command { command, description, state, exit_code, output_trimmed, output_tail, output_lines, duration_ms }` | "Ran cmd · time" (or, when the agent said what the command is for, `description` in Claude's own words, which Codex never gives: those words · time, the command faint under them) with no output in the list, opening to how it ended: the output's last lines (`OUTPUT_TAIL_LINES` = 12) under a count of the lines before them. The output is as a terminal leaves it on screen: no colour codes, and what follows a carriage return writes over the line. The time runs from when the call started running, after any wait for approval, where the provider says (the call's `started_at_ms`: Claude's allow, Codex's duration). When a long command's output lost its start to the bound, `output_trimmed` is set and the opened step says its earlier output was trimmed. A failure shows its exit code where the provider gives one (Codex does; Claude says only that it failed). | partial | full: exit code, duration, streamed output |
| File edit | `FileChange { files, state }` | Each `FileRow` as path +N −N, opening that file's diff. A file in the agent's folder is named from it. A Codex patch that did not land made no file, so a file it would have added reads `Writing`, never `Created`. | full | partial: per-file diff |
| File created, deleted, moved | `FileChange` with `Created { lines }`, `Deleted`, `Moved { to }` | "Created path · 38 lines", "Deleted path", "Moved a → b". | partial | full |
| Tool call | `ToolCall { server, tool, fact, state, result }` | "Used github · create_issue" plus one fact, opening to input and result. | full | full |
| Agent started, subagent stopped | `Child { action, name, host, kind, state, result }` | amux's own `start_subagent`, `start_agent` and `stop_subagent` calls in their own words: "Started payment-tests on build · Codex", "Stopped copy-pass". The machine shows only when it is another one; a failure reads "Could not start …" and opens to why. amux's `list_agents` and `list_hosts` listings are the agent looking around, and hidden. | full | full |
| Subagent | `Subagent { description, continued, state, answer, duration_ms }` | The call that started a subagent its provider runs, or continued it: Claude's Agent call and a SendMessage to it, Codex's spawn and follow-up of a child thread. It opens the subagent's own chat (`Row.opens`); how the subagent stands (running, waiting on you, done, stopped) is its fleet row's, never the call's; its answer once the call returned it. The calls of one turn that opened more than one agent fold into one "N subagents" row with their combined state, opening to each. A call from history names no agent and reads its own `state`. | full | full: a Codex child's description is its fleet title |
| Background process | `Background { command, description, running }` | "Started in background npm run dev"; the running job is listed in the overview. | partial | partial |
| Image | `Image { image, path, generated }` | A thumbnail opening full size on the phone and on a terminal that can draw images; elsewhere a line that opens it. An image Codex generated is presented, so its row has the picture. One Codex viewed is what the tool saw: its row is the line that names it, and an image a Claude tool read is no row. | none | full |
| Slash command output | `SlashOutput { command, args, output }` | The command, then its output block. | partial | partial: a review's notices |

A call's `state` is a `CallPhase`, decided once in the view for both clients: `Asking` while an open ask points
at the call and nothing has decided it (it runs only if the person allows it, and both clients mark it as
waiting on the person), `Pending` when it is announced, not started and asks nobody, `Running`, `Succeeded`,
`Failed`, `Denied` when the person or the agent's rules refused it whatever the call reports after, and
`Cancelled`. A call still in flight when its agent exited is `Cancelled`: nothing runs it on. Each client words
the phase and branches on it, never on its own words.

A provider subagent (Claude's Agent tool, a Codex child thread) is an agent with a chat of its own, which the
call that started it opens: Claude's call row names it (`ClaudeToolCall.child_agent_id`, see
[INTERPRETERS.md](INTERPRETERS.md#claudes-subagents)) and a Codex collab row lists its children
(`CollabWork.agent_ids`). An amux spawn makes an agent with a process of its own ([AGENT_TOOLS.md](AGENT_TOOLS.md)),
found in the fleet like any other: its `Child` row says which agent was started or stopped, from the call's
`AmuxSubagentCall` (the name, host and provider the interpreter read from the call's arguments and answer), and
opens nothing. Every row that opens an agent carries it in `Row.opens`, reads how that
agent stands from the fleet (`app_core::opened_agent`, `group_state`), and is not a step: it ends a run rather than
folding into one. Codex's calls on children that start none (wait, close, interrupt, list) draw nothing.

In a provider subagent's own chat everything is drawn as in any chat: its prompt, thinking, text, tool calls,
asks and the calls that started its own subagents. Its composer has no text box (`Composer::Native { stop }`): it
says Claude or Codex runs this subagent and it takes no messages, and offers Stop where the provider stops one
subagent on request (Claude and Codex), which asks first, naming the subagent. An ask there is answered as any ask is.

![Calls that started subagents, each drawn as its subagent stands in the fleet: at work, waiting on you, done with its answer opened, stopped and failed; then a call from history reading its own state.](figures/vocabulary/row_subagent.light.png)

![Four subagents started in one turn, folded into one row with where they stand, then opened to each call under the row that folds them again.](figures/vocabulary/row_subagent_group.light.png)

![Tool-server calls as steps: one running, one always allowed, one denied with its note under it, and one failed, opened to its result.](figures/vocabulary/row_tool_call.light.png)

![Commands as steps: one waiting for the person's permission, one running, one denied with its note, one that ran, and one failed with its exit code, opened to its last lines of output.](figures/vocabulary/row_command.light.png)

![File changes as steps: an edit across two files with counts, a created file auto-approved, and a deletion with a move waiting for permission.](figures/vocabulary/row_file_change.light.png)

### Session events

| Item | Row kind | How it is drawn | claude | codex |
|---|---|---|---|---|
| Turn finished | `TurnLine { turn, duration_ms, outcome, work, open, loading, unreachable, failed }`, from the turn's record (its duration the provider's measure where it gives one, else the record's start to its end); the turn's closing words come as `Row.closing` | The line of a folded turn, between what opened it and its answer: "Worked for 1m 31s ›", "Stopped after 40s ›" (the person stopped it) with "Stopped" under the answer it cut off, "Failed after 3s ›" in the failure ink with the failure's words under the answer, "Ended after 3m ›" with "Claude exited" under the answer, or with nothing more when the store closed a turn its interpreter left open. The feed hands the closing words over ready, on the row they draw under: the answer, or the line when the turn left none. A turn interrupted so the person's reply could go instead of answering a question worked, since nobody stopped it. Opened, it reads "⌄" and its work draws under it. Without `work` the turn has nothing folded under its line: the line is its words alone, with no "›", and opens nothing. | full | full |
| Compaction | `Compaction { tokens_before, tokens_after, automatic, idle }` | A rule: "Compacted · 148k → 22k"; "Compacted while idle · 248k → 31k" for one amux ran while the agent sat idle. | full | partial: no counts, and not who started it |
| Error | `Error { error_kind, message, attempts, gave_up }` | What failed and what to do. While the provider retries, the retry shows on the activity line instead. | full | full: typed error kind and will-retry |
| Model switched | `ModelSwitch { from, to, reason }` | A notice: "Switched to Sonnet · reason". | full: refusal fallback | full: reroute with reason |
| Session boundaries | `Boundary { kind, exit }` | A rule where the chat above no longer holds: cleared, or amux stopped. A start, resume, restart, fork or exit carries the same conversation on and is not drawn; how an exited agent ended is the composer's to say. Claude's compacted boundary sits beside its compaction row and is not drawn. | full | full |
| Automatic review | `AutoReview { status, status_word, risk, rationale, subject }` | "Auto-approved · low risk", opening to the reviewer's rationale; a status amux has no words for shows the reviewer's own word. | n/a | partial |

![Session boundaries drawn as rules across the chat: cleared, and amux stopped.](figures/vocabulary/row_boundary.light.png)

## The activity line

The moving mark above the composer says the agent is doing something, and its words say what. It is not a row,
so none of it ends up in history. `SessionState::activity()` returns an `Activity` whose `ActivityKind` is
one of:

| Kind | When |
|---|---|
| `Working` | The default whenever the agent is busy and nothing more specific applies, including right after sending and while a reply streams. |
| `Thinking` | A thinking item is still open. |
| `Running { key }` | A tool is in flight, named by its subject. |
| `Subagents { count }` | The parent waits on its children: its calls to subagents still under way, or the tasks it says run. Only the fleet knows of an ask a subagent waits on, so while one of them waits on the person each client words the line from `ChatAgents.live`, the chat's subagents still at work or waiting, as their group's row does: "3 subagents · 2 running · 1 waiting on you". |
| `Compacting` | Until the compaction row lands. |
| `Retrying { attempt, max_attempts, retry_at_ms }` | The provider failed a request and says it will try again. |

`app_core::composer` and each fleet row read it through the view, which names a step still running in the turn
when the newest item says only `Working` (Codex writes reasoning while a command runs). The line is empty unless
the phase is working. The `Activity` carries only when things began: `since_ms`, when what it names began (its
item, or the turn), and `turn_since_ms`, when the turn began. Each client counts the elapsed time from those with
its own clock, so the value holds still while the agent stays at one thing, and only the line's own clock ticks:
the terminal redraws while an agent works and at no other time, and the apps redraw the line alone each second.
A retry counts down to `retry_at_ms` on the same clock.

A chat shows the activity once. `app_core::live_row` names the row that carries it, and every client asks it
(the apps through the chat delta's `live`, the terminal directly): a call in flight carries it with its time; while
the agent gets to its next step the newest step does, untimed; an open thinking row says `Thinking` itself; and
a row that opened subagents says they work, unless one waits on the person. With no such row (after the agent's
words, under a prompt on its way, or for compacting, retrying and the like) the activity takes a line of its own
under the rows: the terminal's running turn ends in it (`Working · 33s`, timed from the turn's start), where
`Worked 6m` stands once the turn ends.

## Asks

An ask takes over the composer's box. The chat above stays visible as context, and the draft is kept. Every kind
of ask has one anatomy, the [`AskCard`](../crates/app-core/src/asks/ask.rs):

- **Head, subject, choices.** What it wants, "1 of 3" when several are open (`position`, `count`), then exactly
  what is being asked about, verbatim (`AskBody`), then the choices.
- **Choices say outcomes.** Each `Choice` is a `ChoiceOutcome` ("Always allow cargo test in this project", never
  rule syntax), with the answer it sends. The likely choice comes first and is marked `primary`. A choice appears
  only when this agent offers it. `takes_note` marks the choices whose note goes back to the agent (a Claude
  denial, a plan sent back, an ACP agent's refusal or decline). `refuses` marks the choices that turn the agent
  down (a denial, with or without stopping, a decline, a plan sent back, and an option the agent offered as a
  refusal, such as an ACP agent's "reject always"); every client sets those apart by that flag alone.
- **Words instead.** Where the card says `reply_instead` (every ACP ask), the person may send their own words
  instead of an answer; a refusal's or a decline's note goes as those words.
- **There is always a way out.** Stop is always in the menu. It is the interrupt: it cancels the turn, which
  dismisses the open ask, and the agent stays live and idle. It never ends the process; stopping or deleting the
  agent does that.
- **Sending, then a row.** After an answer, `CardState` goes `Sending` and the card shrinks to one line until the
  agent confirms; the decision then lands in the chat. A rejection brings the card back as `Rejected(refusal)`:
  the wire's typed `Refusal` reason, which each client words, and the provider's own sentence when it gave one, shown instead. If the connection dropped before any reply,
  `NotConfirmed` offers resend and discard; nothing is resent on its own. An exited agent's open asks are drawn `Dismissed`, and the composer offers Resume where the agent can be resumed.

An answer names its ask by key, so any open ask can be answered from any client, not only the head one. Before
CaughtUp a card is drawn only if the inventory entry says the agent needs you, so an ask already answered on
another device does not flash from a cached snapshot.

### Permissions

The body is `Command` (command, working directory, reason, description), `Edit` (path, file count, counts, the
patch and the new file's line its first change lands on) or `Tool` (server, tool and
pretty-printed arguments; for Claude's web fetch and web search, the address or the words, as Claude's own dialog
shows them). The edit's patch is a `FilePatch` for each file: in a patch of several files, the file its part is
in, with its path and what happens to it (added, deleted, moved, edited); then its `PatchHunk`s, each with where
it starts in the old and new file when the patch says, and its `PatchLine`s (added, removed or context, numbered
where the patch says). A landed edit's head under its row carries its first file's hunks the same way. The hunks
are kept apart in the data because their lines are not neighbours in the file: each is coloured as code of its
own, so a comment or string one leaves open does not colour the next, and no client joins or splits them. A
notebook edit's lines are the cell's new source. A file's header
lines are dropped and only outside a hunk, so a removed `-- comment` or an added `++i` stays a line of the patch;
a file Codex adds or deletes whole reads as added or removed lines. Each client decides whether to draw a
hunk's start: the terminal names the first change's line beside the path, the phone draws each hunk's start
as its line in the new file, the Mac a rule between hunks. A Claude edit is only the text replaced and the text
replacing it, so its lines carry no numbers and no line; each of its replacements is a hunk of its own.

| Outcome | Offered by |
|---|---|
| `AllowOnce` | every kind |
| `AllowAlways { subjects, directories, mode, scope }` | Claude: one per scope the provider suggested, its rule lifted to plain words; `Scope` is `Session`, `Project` (this project, for this person), `ProjectShared`, `User` (every project) or another destination |
| `AllowForSession` | Codex |
| `AllowAlways { subjects, scope: Session }` | Codex's "don't ask again" on a patch, which covers the patch's files: `subjects` are those files |
| `AllowSimilar { prefix }` | Codex: the exact command prefix it would allow |
| `AllowNetwork { hosts }` | Codex: a network rule naming the hosts |
| `Deny { stops }` | every kind |
| `DenyAndStop` | every kind, beside a denial that lets the agent carry on |
| `Offered { name, refuses }` | ACP: an option amux has no outcome of its own for (always allow, always reject, or one the agent names otherwise), worded with the agent's `name`; `refuses` when the agent marks it a rejection |

![A command permission from Claude in the composer's box: the command and why, yes, always allow the command in this project, don't ask again this session, and no, which takes a note; the first of three open asks.](figures/vocabulary/ask_command.light.png)

![A Codex command approval: yes, allow commands starting with the same prefix, allow network access to the host it names, and no.](figures/vocabulary/ask_codex_command.light.png)

### Questions

`AskBody::Question` holds one `QuestionView` per question: header, question, options (each with a description,
an optional preview, and "(Recommended)" lifted out of the label into `recommended`), `multi_select`,
`allow_other` ("Something else…", always last) and `secret` (a typed answer is hidden, and the row later reads
"answered (hidden)"). The client builds the answer with `question_answer(card, responses)`, one
`QuestionResponse` per question: the options `picked`, the words typed as `other`, and a note. A multi-select
sends its ticks and the typed words together; a single choice is one or the other; neither skips the question.

- One pick-one question without previews answers on the pick.
- Several picks, several questions, previews and "Something else" collect picks and send from a review screen,
  where every answer shows before sending.
- Several questions go one at a time, with the headers as steps.
Every client offers three more actions on every question, whatever the agent:

- Skip: a question may be left unanswered. The review reads it skipped, the answer leaves it out, and Send is
  never blocked by one.
- Note: a note may go out with each question's answer.
- Reply: instead of answering, the person may reply in their own words; the answer carries the words and
  whatever was answered so far, and the row reads replied instead.

![One pick-one question with the recommended option tagged and Something else last.](figures/vocabulary/ask_question_single.light.png)

### Plans, forms and the rest

| Body | Choices |
|---|---|
| `Plan { title, body }` | `ApprovePlan` with no `mode`, `ApprovePlan { mode, mode_name }` where the provider offers to switch permission as the work starts (Claude's own plan approval moves to auto mode where Claude offers it, to accept edits otherwise; the ask names which, and each client words the choice from that name, "Yes, and switch to auto"), and `SendBack`, whose note says what should change. Codex proposes plans in plan mode with no approval step; its plan is a prose row and you reply in the composer. |
| `Form { server, message, fields }` | `Submit` and `Decline`. The view reads the tool server's schema once into fields in the order it writes them, each text, a number, a toggle, one choice or several picks, with its title, whether it is required, the limits the schema sets and what it starts holding: the schema's default, else nothing entered or chosen and a toggle off. The client draws native controls and holds what is entered as a `FormValue` per field; `form_problems` says what keeps each field back and `form_answer` builds the Submit. An untouched toggle is sent off, and a required one is answered by it; text is sent without its surrounding spaces, and a whole number as a whole number. |
| `Link { server, message, url }` | `OpenLink` and `Decline`. |
| `Access { reason, read, write, network, hosts }` | `GrantForTurn`, `GrantForSession` and `Deny` (Codex). A grant covers everything the agent asked for; the row records what was granted and for how long. |

A plan's title is its first line when that line is a `#` heading, past any blank lines, unless the heading only
says "plan"; the body is the rest. While the first line is still arriving there is no title yet, so a heading
never shows half-written as prose. The view splits the plan once, for the card and for the row it becomes, and
both clients draw the title and body they are handed.

![A plan's decision in the composer's box, the plan itself in the feed above: implement the plan, implement it and switch to the permission the agent offers, or keep planning with a note.](figures/vocabulary/ask_plan.light.png)

![A form from a tool server, a step per field in the server's order, the first a required text field, with decline as the way out.](figures/vocabulary/ask_form.light.png)

## ACP agents

An ACP agent reports far less shape than Claude or Codex, so its items map onto the shared rows by what the
agent says each one is:

- **Messages and thinking** are `Prose` and `Thinking`; your prompt is `Prompt`, with withdraw on a queued one
  and send-now only where the agent's capabilities say `sends_now`. An image, audio or file the agent presents in
  a message is an attachment at its place in the `Prose`; one inside a tool call is not drawn there. What
  `attach_file` or image generation presented and the reply does not show stands under the finished turn's
  line, as a `Prose` of its attachments alone.
- **A tool call** goes by its kind: a read, search or fetch is `Explore` (a search names its title, a read or
  fetch the first place the call names, else its title; a title that only repeats the tool's name, as agents
  title a call just begun, is left off); an execute is `Command`, its command the one the interpreter read from
  the field the agent writes it in (`AcpTool.command`), else its title; an edit, delete or move is `FileChange` from the call's diffs, else the places it names; anything else is
  `ToolCall` under its title. An ACP diff's texts carry no place in the file (OpenCode sends the whole file,
  Antigravity and Grok the fragment they replace), so a new file's lines are numbered, and another edit's only where
  the agent says beside ACP where its texts start (Grok's diff `_meta`, OpenCode's patch in its raw output); any
  other edit names no line (a call's location says what it touches, not where the texts start). A `Command`'s exit
  code comes from the call's raw output where the agent puts one there, and a call Grok's own reviewer is deciding on
  waits, with no output, until it runs or is denied. amux's own tools, which agents name in several ways and the interpreter
  names once (`AcpTool.amux_tool`, with `amux_subagent` for a start or stop), are amux's rows (`Child` and the rest), as for the other kinds.
- **A notice** is `Notice { reason, severity, title, text }`: what the agent says about its session (`Agent`), or
  why a turn stopped short (`Refusal`, `MaxTokens`, `MaxTurnRequests`), as a note, a warning or an error. An error
  notice marks the row failed. A turn stopped short carries only its typed reason, which each client words,
  and a turn that stopped at a limit reads as finished rather than failed, since its notice says which limit. Errors are `Error`, compaction is `Compaction`, and an item this build cannot read
  is `Unrecognized`.
- **A permission ask** offers exactly the options the agent sent, in its order: allow once is `AllowOnce`, reject
  once is `Deny` with a note, and the rest are `Offered`. Its body is a `Command`, an `Edit` from the call's diffs,
  or a `Tool` with the call's title and input.
- **A form or a link the agent asks itself** is `Form` or `Link` named for the agent, with `Submit` or `OpenLink`
  and a `Decline` that takes words instead. The tool call it names as its own (Antigravity's and Grok's question
  tools) is `Hidden`: the ask's row is its only trace, as Claude's question is, and it is no step of a run. A field whose answers are titled constants (`oneOf` of `const` and
  `title`, or for several an array whose `items` are `anyOf` of them) arrives as a choice of the titles, one or
  several, and the agent is sent the constant of each one picked.
- **Grok's question tool** is an `AskBody::Question` card, as Claude's and Codex's are, and settles as a
  `Questions` row: each question with its options, one answer or several as Grok says, and your own words allowed
  for each. Skipping every question declines them, and Grok goes on with its own judgment. Its call is `Hidden`,
  as a form's is.
- **Session facts.** Settings are picks of the agent's models, efforts and modes.
  A new agent starts on the agent's own mode unless the person picks one: the agent marks none of its modes
  normal, so none is chosen for it.
- **An exited ACP agent** that offered no way to reopen a session has no Resume: its composer is `Ended`.
- **Attachments**: an image goes only to an agent that takes images, and a client refuses one before storing it.
  Every agent takes files.

![What an ACP agent says about its own session: a note, a warning, a turn that reached the model's token limit, and an error with what to do.](figures/vocabulary/row_notice.light.png)

## In the chat afterwards

Once settled, an ask leaves one of two things behind, because rows are one per item:

- **A permission decision is meta on the tool call's own row**, since the ask pointed at that item. `Row.decision`
  is a `Decision` with its `DecisionView` (`Allowed`, `Denied`, `AutoApproved`, or `Dismissed` when a fact closed
  it without saying how), the `scope` and the `note` when the provider says them. A scope the provider does not say is left off
  rather than guessed.
- **An ask that is the work is its own row**, `RowKind::Ask(AskRow)`, which resolves in place: `Question`
  (Claude's question tool: its questions, then each `AnswerView` with the picks, what was typed and whether it was
  hidden, whether it was skipped, and the note), `Questions` (Codex and Grok), `Plan` with its title, body, `PlanVerdict`, the permission an approval switched to (`mode`, `mode_name`) and send-back note, `Form` with the
  fields sent by their titles (the name where the form gives none), `Link`, and `Grant` with what was `Granted` and for how long. Each carries a
  `Resolution`: `Open`, `Answered`, `Declined`, `Cancelled` or `Dismissed`.

The attention ink is reserved for what needs you and for failures: `Row.attention` is set when an open ask points at the
row or the row failed.

![Asks that became rows: a question answered with a note, two questions answered, one of two skipped with a note, a reply instead of two questions, a plan approved and one sent back with its note, three fields sent to a tool server, a link declined, and write access granted for the turn.](figures/vocabulary/row_ask.light.png)

## Session facts

`overview(state)` returns the `Overview`, what is still in flight around the chat; each part is empty or
`None` when there is nothing to show. The composer's edge reads it folded and the overview reads it whole:

| Field | Shown | claude | codex |
|---|---|---|---|
| `tasks` | "3/7 · Updating the pairing copy", opening to the list (Claude's task list, Codex's plan steps) | partial | full |
| `jobs` | Each background job still running: its command, when it started, the step that started it, and its own stop where the kind has one (behind a confirm; `Stopping…`; the provider's refusal). A provider subagent's own job is left out: its composer stops it. | partial | partial |
| `failed_servers` | Only tool servers that failed to start or need signing in | full | full |
| `limit_reached` | Nothing until a limit stops the agent, then when it is over. What is left before then is the account's, on the Usage page | full | full |

Beside it, read from the same state:

| Function | Shown | claude | codex |
|---|---|---|---|
| `controls(state)`: the model's name, the effort in force, a permission or mode other than the normal one | Composer facts and the settings view | full | full |
| `sign_in(state)` | A notice above the composer when there is a problem; the composer still sends, which is how to try again | full | full |

`change_totals(state)` counts what the agent has changed, for the way to its review beside its name and in its
overview. A client that lists the files too, as the terminal does, asks the agent's host with `GetChanges` and draws
`changes(answer)`: the changed files by folder, root files first, renames with their old path, and the base branch the
host compared against. Both are everything since its branch left its base, committed or not, which is what the review
opens on, so the three agree. The host picks the base by the default rule `GetChanges` and reviews share; with none to
count from, all three are the uncommitted work. On the base branch itself, with no upstream to count from, the count
and the list hold the uncommitted work while a review goes on from the commit it began at, so it keeps what was
committed since. A review keeps the base branch it began with unless the page names another.

`settings(state)` is the settings view, read from the agent's catalogue: the offered models with their efforts,
the permissions (how much the agent may do without asking), the modes (how it works: whether it plans first,
Codex's, Claude's and Antigravity's plan beside a mode that does not plan, and an ACP agent's other modes), the
commands the agent offers, and for each setting whether there is anything to pick (`changeable`). A client with room shows plan as a
toggle beside the permissions; one that steps settings with a single key takes `cycle_step` (`next_setting` for a
running agent), which, where choosing a permission ends planning (`OfferedMode.holds_permission`: Claude
and Antigravity), runs one cycle through the permissions that still ask with plan among them, where the
catalogue's plan mode says (`OfferedMode.after_permission`), stepping off plan onto a permission as Claude Code's
own Shift+Tab does. The catalogue marks the mode that plans (`plans`), whether it shares the permission's setting
(`holds_permission`), and the mode that does not plan (`not_planning`); a client reads those, never a provider's
name. Every choice carries the name a person reads: the catalogue's, else for the running model the
interpreter's, else its value. A permission is settable only while a model it names runs. Codex settings that match
no named permission are reported as `custom`.

## Hidden

Never a row; kept in debug reports: hook started and finished (a notice only when a hook failed), startup
details, thinking-token estimates, tool progress ticks (which feed the activity line), tool summaries,
command-list changes, persisted files, plugin installs, memory recall, prompt suggestions, context reminders
injected into a turn, checkpoints, session-state changes and model verification metadata.

Some hidden facts are journal records: items kept, keyed and replicated like any other, that no client draws as a
row. Claude's `ClaudeStatus` items (Claude's "compacting" and "requesting", typed, with its own word kept;
"compacting" is what the activity line reads until the compaction row lands) map to `RowKind::Hidden` in the view.
A failed tool server's startup (the snapshot's server list carries it) and Codex's whole-turn patch become no item
at all. A body this build cannot decode is an
`Unrecognized` row, never hidden.

## Claude versus Codex

Far more is shared than not, and differences show up as extra choices or extra meta on the same object, never
as a different screen.

**Shared:** messages with images; streaming replies; thinking or reasoning; commands, edits, web search and
tool-server calls; subagents; a task list or plan steps; compaction, stop and errors with retry; context, model,
effort, a limit reached and tool-server health; permission once, for longer, or deny; structured questions with an
"Other" answer; forms from tool servers.

**Claude only:** question previews and multi-select, up to four questions; plan approval that switches
permission as the work starts; scope choices tied to saved rules and directories; cost per turn.

**Codex only:** exit codes and durations on commands; "allow similar commands" and
per-host network rules; decline and stop as a separate choice (Claude has it too); access grants for
files and network; secret answers to questions; image generation; automatic reviewer verdicts and model
reroutes; working notes marked apart from the final answer.

## What interpreters and views must cover

The contract is enforced at both ends.

**The interpreters.** [`crates/interpret/tests/coverage.rs`](../crates/interpret/tests/coverage.rs) reads
`vocabulary.toml`, which must hold every catalogue row C1 to C31 in order. For each row and each kind whose mark
is full or partial:

- its `carriers` must name real places in that kind's wire bodies: `item:<arm>` (or `item:<arm>.<field>`) in the
  kind's item message, `snapshot:<field>` in its snapshot, `ask:<arm>` in its ask. The test walks the wire
  descriptor set, so a carrier naming a field that does not exist fails;
- some line of a golden under `crates/interpret/fixtures/<kind>/` must show it: every string in the row's
  `golden` list appears on one line, and none prefixed with `!` does.

A row marked none or n/a must name no carriers and no goldens. Run it with
`scripts/buck2 run //crates/interpret:integration -- ^coverage::`. Adding a row to the catalogue means adding it to `vocabulary.toml`
and raising the row count in the test; a provider that starts reporting something means raising its mark and
naming the carrier and the golden line that shows it.

**The views.** [`crates/app-core/tests/goldens.rs`](../crates/app-core/tests/goldens.rs) replays every interpreter
fixture of every kind, commits its emission the way the daemon does, reduces it into a `SessionState`, and
records into `crates/app-core/tests/goldens/<kind>/<fixture>.golden` where the ask card (with its choices) and the
composer (queue, prompts underway and refused) moved after each frame, then the rows, overview and settings the
fixture leaves. Authored goldens cover inputs and composer states;
`views.rs` checks row invariants over random windows; `answers.rs` checks that the interpreter accepts the input
each card's choices build. These goldens are the content oracle for all clients. Rewrite them with
`just goldens //crates/app-core:integration` and review the diff.

**The renderers.** The terminal draws each component once from authored view values
([`crates/tui/src/chat/draw.rs`](../crates/tui/src/chat/draw.rs)), in light and dark, into the text goldens
under `crates/tui/tests/golden/` (`just test-tui`; rewrite with `just goldens //crates/tui:unit`). Because
`app-core`'s goldens already prove the projection per kind, one drawing of each component is the whole terminal
claim.

## Regenerating these images

The pictures on this page are rendered by `amux-shot` from the same components the terminal's goldens draw
([`crates/shot/README.md`](../crates/shot/README.md)):

```sh
just shot -- render <fixture>... --theme light --out docs/figures/vocabulary
```

naming each `fixture` [the manifest](figures/vocabulary/manifest.json) lists, then update each entry's `sha256`. `just docs-check` verifies every image's hash
against the manifest, so a stale or hand-edited rendering fails.
