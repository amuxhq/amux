//! Around the composer: context use, a sign-in problem, the composer's mode
//! and tokens, the queued prompts and this client's unconfirmed inputs.

use serde::Serialize;
use ui_state::{Activity, Composer, InputState, InputWhat, Refusal, SessionState, Waiting};
use wire::SignInState;

use crate::segments::{ProsePart, Segment, prose_parts, segments};
use crate::settings::CommandView;

/// Context use from here on is near full, which a client may set apart.
pub const CONTEXT_NEAR_FULL_PERCENT: u64 = 80;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ContextView {
    pub used_tokens: u64,
    #[uniffi(default = None)]
    pub window_tokens: Option<u64>,
    #[uniffi(default = None)]
    pub percent: Option<u64>,
    /// At or past [`CONTEXT_NEAR_FULL_PERCENT`] of the window.
    pub near_full: bool,
}

/// How much of its context window the agent uses, once it has said.
pub fn context(state: &SessionState) -> Option<ContextView> {
    let agent = state.agent_state();
    agent.context.known.then(|| {
        let percent = agent
            .context
            .window_tokens
            .filter(|window| *window > 0)
            .map(|window| agent.context.used_tokens * 100 / window);
        ContextView {
            used_tokens: agent.context.used_tokens,
            window_tokens: agent.context.window_tokens,
            percent,
            near_full: percent.is_some_and(|percent| percent >= CONTEXT_NEAR_FULL_PERCENT),
        }
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SignInView {
    pub state: SignInState,
    pub account: String,
    /// The provider's words for what went wrong; empty when the chat's
    /// newest finished turn failed with them, since its line already says
    /// them there and the notice says only what to do.
    pub message: String,
    /// Who needs signing in to: the provider's name, as its host gives it.
    pub provider_name: String,
    /// What a person does to sign in, in the provider's words as its host
    /// gives them ("Run `opencode auth login` in the terminal"); empty when
    /// nothing is known. Code is marked with backticks.
    pub hint: String,
}

/// The agent's account, only when it needs signing in: a notice above the
/// composer, which still sends. Nothing in amux can sign in for the
/// provider, so sending is how someone who signed in elsewhere tries again;
/// the provider's next good answer clears it.
pub fn sign_in(state: &SessionState) -> Option<SignInView> {
    let agent = state.agent_state();
    match agent.sign_in.state() {
        SignInState::SignedOut | SignInState::Failed => Some(SignInView {
            state: agent.sign_in.state(),
            account: agent.sign_in.account.clone(),
            message: if said_by_failed_turn(state, &agent.sign_in.message) {
                String::new()
            } else {
                agent.sign_in.message.clone()
            },
            provider_name: state.provider_name(),
            hint: state
                .host()
                .and_then(|host| host.provider(&state.agent().provider))
                .and_then(|offered| offered.descriptor.as_ref())
                .map(|descriptor| descriptor.sign_in_hint.clone())
                .unwrap_or_default(),
        }),
        SignInState::Unspecified | SignInState::SignedIn => None,
    }
}

/// Whether the chat's newest finished turn failed with `words`: a failed
/// sign-in fails the turn it cut short with the provider's own words.
fn said_by_failed_turn(state: &SessionState, words: &str) -> bool {
    let words = words.trim();
    !words.is_empty()
        && state
            .transcript()
            .turns()
            .rev()
            .find(|turn| turn.finished())
            .is_some_and(|turn| {
                turn.record.outcome == wire::TurnOutcome::Failed as i32
                    && turn.detail().trim() == words
            })
}

/// The composer as the chat draws it: Send, Resume for an exited agent,
/// waiting while drafting continues, or no text box at all for a subagent
/// its parent's provider runs; with the activity line inside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ComposerView {
    pub mode: Composer,
    #[uniffi(default = None)]
    pub activity: Option<Activity>,
}

pub fn composer(state: &SessionState) -> ComposerView {
    let mode = state.composer();
    ComposerView {
        // With the host out of reach the phase is the last one heard, not
        // what the agent is doing: no clock counts a turn that may be over.
        activity: match mode {
            Composer::Waiting(Waiting::Detached) => None,
            _ => crate::fleet::activity(state),
        },
        mode,
    }
}

/// A queued prompt under the composer.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct QueuedRow {
    pub input_id: wire::ByteKey,
    pub text: Vec<Segment>,
    /// Who queued it: None for a person, the agent's name for an agent.
    #[uniffi(default = None)]
    pub from_agent: Option<String>,
    /// Reads "steered" until its reflection lands.
    pub steered: bool,
    pub can_withdraw: bool,
    /// Send now steers it into the running turn.
    pub can_send_now: bool,
}

pub fn queue_rows(state: &SessionState) -> Vec<QueuedRow> {
    let live = state.can_send();
    let sends_now = state.capabilities().sends_now;
    state
        .queue()
        .into_iter()
        // A continuation after a restart is nobody's to withdraw or send.
        .filter(|row| !wire::experimental::continued(&row.entry.experimental))
        .map(|row| {
            let from_agent = match row
                .entry
                .sender
                .as_ref()
                .and_then(|sender| sender.value.as_ref())
            {
                Some(wire::sender::Value::Agent(agent)) => Some(agent.name.clone()),
                _ => None,
            };
            QueuedRow {
                input_id: wire::ByteKey(row.entry.input_id.clone()),
                text: segments(&row.entry.text, &row.entry.attachments, &row.entry.input_id),
                from_agent,
                steered: row.steered,
                can_withdraw: live && !row.steered,
                // Only an agent known to take a prompt into its running
                // turn is offered it; the rest send it when the turn ends.
                can_send_now: live && !row.steered && sends_now,
            }
        })
        .collect()
}

/// Where a prompt on its way is drawn: where it was sent to (see
/// `SentInput::in_feed`), so a prompt does not jump as the agent starts
/// work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum Lands {
    Feed,
    Queue,
}

/// How a prompt of this client's is on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum Underway {
    /// Sent; `waiting` while the link to the agent's host is down, which
    /// is what the prompt waits for.
    Sending { waiting: bool },
    /// The connection dropped before a reply, and catching up found it
    /// neither queued nor in the transcript: only the person can say
    /// whether to send it again or discard it.
    MayNotHaveArrived,
}

/// A prompt of this client's on its way to the agent. Its words come
/// parsed, as its row's will once it lands, so it reads the same before and
/// after.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct SentPrompt {
    pub input_id: wire::ByteKey,
    pub text: Vec<ProsePart>,
    pub lands: Lands,
    pub underway: Underway,
}

/// A prompt the agent refused. Its words go back to the composer, with
/// why, and it is forgotten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RefusedPrompt {
    pub input_id: wire::ByteKey,
    pub reason: Refusal,
}

/// A new agent's first message as its chat draws it from the press, before
/// the agent's host has made the agent and so before any session of it
/// exists: on its way to the feed's end, where the agent's own row of it
/// takes its place, read the same.
pub fn first_prompt(text: &str, attachments: &[wire::Attachment], input_id: &[u8]) -> SentPrompt {
    SentPrompt {
        input_id: wire::ByteKey(input_id.to_vec()),
        text: prose_parts(segments(text, attachments, input_id), false),
        lands: Lands::Feed,
        underway: Underway::Sending { waiting: false },
    }
}

/// This client's prompts on their way, in the order they will land: those
/// sending first, then those that may not have arrived, which wait last in
/// the queue for the person. A prompt the agent's queue lists is its queue
/// row's to draw.
pub fn prompts_underway(state: &SessionState) -> Vec<SentPrompt> {
    let listed: Vec<&[u8]> = state
        .queue()
        .iter()
        .map(|row| row.entry.input_id.as_slice())
        .collect();
    let caught_up = state.caught_up();
    let mut sending = Vec::new();
    let mut unconfirmed = Vec::new();
    for sent in state.inputs().iter() {
        let InputWhat::Prompt { text, attachments } = &sent.what else {
            continue;
        };
        if listed.contains(&sent.id.as_slice()) {
            continue;
        }
        let prompt = |lands, underway| SentPrompt {
            input_id: wire::ByteKey(sent.id.clone()),
            text: prose_parts(segments(text, attachments, &sent.id), false),
            lands,
            underway,
        };
        let waiting = Underway::Sending {
            waiting: !caught_up,
        };
        let place = if sent.in_feed {
            Lands::Feed
        } else {
            Lands::Queue
        };
        match &sent.state {
            // Accepted into the queue before a snapshot lists it.
            InputState::Queued => sending.push(prompt(Lands::Queue, waiting)),
            InputState::Sent => sending.push(prompt(place, waiting)),
            InputState::Uncertain if !caught_up => sending.push(prompt(place, waiting)),
            InputState::Uncertain => {
                unconfirmed.push(prompt(Lands::Queue, Underway::MayNotHaveArrived))
            }
            InputState::Rejected(_) | InputState::Settled => {}
        }
    }
    sending.extend(unconfirmed);
    sending
}

/// This client's prompts the agent refused, with why.
pub fn refused_prompts(state: &SessionState) -> Vec<RefusedPrompt> {
    state
        .inputs()
        .iter()
        .filter_map(|sent| match (&sent.what, &sent.state) {
            (InputWhat::Prompt { .. }, InputState::Rejected(reason)) => Some(RefusedPrompt {
                input_id: wire::ByteKey(sent.id.clone()),
                reason: reason.clone(),
            }),
            _ => None,
        })
        .collect()
}

/// What an agent does not take in a prompt. Every agent takes files, as a
/// reference in the prompt's words where it takes nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Untaken {
    Images,
}

/// What the agent would not take of a file with this mime type, attached to
/// a prompt: an image where it takes no images. None when it takes it. Only
/// a type the providers read natively goes as an image; any other, an SVG
/// say, goes as a file, which every agent takes. A client asks before
/// storing the file, so a person learns at once rather than when the prompt
/// is refused.
pub fn untaken_file(state: &SessionState, mime: &str) -> Option<Untaken> {
    (attachments::native_image_type(mime) && !state.capabilities().images)
        .then_some(Untaken::Images)
}

/// The first of a prompt's attachments the agent would not take. Words
/// pasted as an attachment and a web page's comments go as text, which
/// every agent takes.
pub fn untaken(state: &SessionState, attachments: &[wire::Attachment]) -> Option<Untaken> {
    untaken_by(&state.capabilities(), attachments)
}

/// The same for an agent not started yet, by what its host says the picked
/// agent can do: a new agent's first message is checked before anything is
/// created or stored.
pub fn untaken_by(
    can: &wire::AgentCapabilities,
    attachments: &[wire::Attachment],
) -> Option<Untaken> {
    use wire::attachment::Of;
    attachments
        .iter()
        .find_map(|attachment| match &attachment.of {
            Some(Of::Image(_)) if !can.images => Some(Untaken::Images),
            _ => None,
        })
}

/// Text pasted into a draft at least this many lines long joins it as one
/// text attachment instead of as words.
pub const PASTE_LINES: usize = 8;
/// Text pasted into a draft at least this many characters long joins it as
/// one text attachment instead of as words.
pub const PASTE_CHARS: usize = 1_000;

/// Whether text arriving in a draft in one paste joins it as one text
/// attachment rather than as words: [`PASTE_LINES`] lines or
/// [`PASTE_CHARS`] characters. A last line break ends a line rather than
/// starting one.
pub fn pastes_as_attachment(text: &str) -> bool {
    text.lines().count() >= PASTE_LINES || text.chars().count() >= PASTE_CHARS
}

/// The block that quotes `words` into a draft whose text before the cursor
/// is `before`: each line of the words as a markdown `> ` line (an empty
/// one as a bare `>`), on lines of their own with a blank line before them
/// when the draft has words already, and a blank line after, so the reply
/// starts right after the block. Every client quotes this way, the terminal
/// at its cursor and the phones and the Mac at the draft's end.
pub fn quote_block(before: &str, words: &str) -> String {
    let mut block = String::new();
    if !before.is_empty() {
        if !before.ends_with('\n') {
            block.push('\n');
        }
        if !before.ends_with("\n\n") {
            block.push('\n');
        }
    }
    for line in words.lines() {
        block.push('>');
        if !line.is_empty() {
            block.push(' ');
            block.push_str(line);
        }
        block.push('\n');
    }
    block.push('\n');
    block
}

/// `draft` with `words` quoted at its end (see [`quote_block`]), the reply
/// to be typed after it.
pub fn quoted(draft: &str, words: &str) -> String {
    let mut out = draft.to_owned();
    out.push_str(&quote_block(draft, words));
    out
}

/// How one character of a draft reads where it is typed: markdown shown as
/// it will read without hiding a mark, so the cursor and the draft's length
/// never depend on the styling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DraftInk {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    /// A `*`, `_` or `` ` `` that asks for a style: kept, and receding.
    pub mark: bool,
    /// On a quoted line, a line starting `>`.
    pub quote: bool,
    /// The `>` a quoted line starts with: drawn as a rail where a client
    /// can, receding where it cannot.
    pub rail: bool,
}

/// A run of a draft that reads alike, `start..end` counted in UTF-16 code
/// units, as the phones' and the Mac's text fields count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DraftRun {
    pub start: u32,
    pub end: u32,
    pub ink: DraftInk,
}

/// The ink of every character of `text`, one per `char`. The parser is the
/// chat's, so `2 * 3 * 4` stays plain, and an unclosed `**` until it closes.
pub fn draft_inks(text: &str) -> Vec<DraftInk> {
    use pulldown_cmark::{Event, Options, Parser, Tag};

    let mut chars_at = vec![0usize; text.len() + 1];
    let mut count = 0;
    for (byte, c) in text.char_indices() {
        chars_at[byte..byte + c.len_utf8()].fill(count);
        count += 1;
    }
    chars_at[text.len()] = count;
    let mut out = vec![DraftInk::default(); count];

    let mut start = 0;
    for line in text.split('\n') {
        let chars = line.chars().count();
        if line.starts_with('>') {
            for ink in &mut out[start..start + chars] {
                ink.quote = true;
            }
            out[start].rail = true;
        }
        start += chars + 1;
    }

    let mut styled = |range: std::ops::Range<usize>, marks: usize, set: fn(&mut DraftInk)| {
        let (from, to) = (chars_at[range.start], chars_at[range.end]);
        if to < from + 2 * marks {
            return;
        }
        for ink in &mut out[from..from + marks] {
            ink.mark = true;
        }
        for ink in &mut out[to - marks..to] {
            ink.mark = true;
        }
        for ink in &mut out[from + marks..to - marks] {
            set(ink);
        }
    };
    for (event, range) in Parser::new_ext(text, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::Strong) => styled(range, 2, |ink| ink.bold = true),
            Event::Start(Tag::Emphasis) => styled(range, 1, |ink| ink.italic = true),
            Event::Code(_) => {
                let ticks = text[range.clone()]
                    .chars()
                    .take_while(|c| *c == '`')
                    .count();
                styled(range, ticks, |ink| ink.code = true);
            }
            _ => {}
        }
    }
    out
}

/// [`draft_inks`] as runs of the draft that read alike and differ from
/// plain text, in UTF-16 code units. The phones and the Mac style their
/// drafts from these, as the terminal does from the inks.
#[uniffi::export]
pub fn draft_runs(text: &str) -> Vec<DraftRun> {
    let mut runs: Vec<DraftRun> = Vec::new();
    let mut at = 0u32;
    for (c, ink) in text.chars().zip(draft_inks(text)) {
        let width = c.len_utf16() as u32;
        match runs.last_mut() {
            Some(run) if run.end == at && run.ink == ink => run.end += width,
            _ if ink != DraftInk::default() => runs.push(DraftRun {
                start: at,
                end: at + width,
                ink,
            }),
            _ => {}
        }
        at += width;
    }
    runs
}

/// One of the agent's commands matching the word a draft ends in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct CommandMatch {
    pub command: CommandView,
    /// The draft once the command is picked: a "/" command is the whole
    /// draft, a mention takes the place of the word being typed, and a
    /// space follows either.
    pub picked: String,
}

/// The agent's commands matching the word a draft ends in, in the agent's
/// order: "/" commands when the whole draft is one "/word", and commands
/// typed anywhere (a Codex "$" skill) when the draft ends in their sigil
/// and a word, at its start or after a space. A name matches by prefix,
/// ignoring case, or by prefix after a plugin's namespace. `commands` is
/// the settings view's list, which already leaves out what the agent
/// cannot run.
pub fn command_matches(commands: &[CommandView], draft: &str) -> Vec<CommandMatch> {
    let Some(start) = draft.rfind(['/', '$']) else {
        return Vec::new();
    };
    if !draft[..start].is_empty() && !draft[..start].ends_with(char::is_whitespace) {
        return Vec::new();
    }
    let (sigil, word) = draft[start..].split_at(1);
    if word.contains(char::is_whitespace) {
        return Vec::new();
    }
    let word = word.to_lowercase();
    commands
        .iter()
        .filter(|command| {
            command.sigil == sigil
                && (command.anywhere || start == 0)
                && name_matches(&command.name, &word)
        })
        .map(|command| {
            let kept = if command.anywhere {
                &draft[..start]
            } else {
                ""
            };
            CommandMatch {
                command: command.clone(),
                picked: format!("{kept}{}{} ", command.sigil, command.name),
            }
        })
        .collect()
}

fn name_matches(name: &str, word: &str) -> bool {
    let name = name.to_lowercase();
    name.starts_with(word)
        || name
            .split_once(':')
            .is_some_and(|(_, after)| after.starts_with(word))
}

#[cfg(test)]
mod quote_tests {
    use super::{DraftInk, DraftRun, draft_runs, quote_block, quoted};

    #[test]
    fn a_quote_into_an_empty_draft_starts_it() {
        assert_eq!(quoted("", "one\n\ntwo"), "> one\n>\n> two\n\n");
    }

    #[test]
    fn a_quote_after_words_stands_a_blank_line_below_them() {
        assert_eq!(quoted("See:", "it"), "See:\n\n> it\n\n");
        assert_eq!(quote_block("See:\n", "it"), "\n> it\n\n");
        assert_eq!(quote_block("See:\n\n", "it"), "> it\n\n");
    }

    #[test]
    fn a_draft_reads_its_markdown_in_runs_counted_as_text_fields_count() {
        let ink = |set: fn(&mut DraftInk)| {
            let mut ink = DraftInk::default();
            set(&mut ink);
            ink
        };
        let run = |start, end, ink| DraftRun { start, end, ink };
        let quote = ink(|i| i.quote = true);
        let rail = ink(|i| {
            i.quote = true;
            i.rail = true;
        });
        let mark = ink(|i| i.mark = true);
        assert_eq!(
            draft_runs("> it\n\nso **this**"),
            vec![
                run(0, 1, rail),
                run(1, 4, quote),
                run(9, 11, mark),
                run(11, 15, ink(|i| i.bold = true)),
                run(15, 17, mark),
            ]
        );
        // An emoji is two UTF-16 units; `2 * 3 * 4` is no emphasis.
        assert_eq!(
            draft_runs("😀 `x`"),
            vec![
                run(3, 4, mark),
                run(4, 5, ink(|i| i.code = true)),
                run(5, 6, mark)
            ]
        );
        assert_eq!(draft_runs("2 * 3 * 4"), vec![]);
    }
}
