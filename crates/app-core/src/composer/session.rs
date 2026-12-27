//! Around the composer: a sign-in problem, the composer's mode and tokens,
//! the queued prompts and this client's unconfirmed inputs.

use serde::Serialize;
use ui_format::segments::{ProsePart, Segment, prose_parts, segments};
use ui_state::{Activity, Composer, InputState, InputWhat, Refusal, SessionState, Waiting};
use wire::SignInState;

use crate::settings::choices::CommandView;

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
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SessionComposer {
    pub mode: Composer,
    pub activity: Option<Activity>,
}

pub fn composer(state: &SessionState) -> SessionComposer {
    let mode = state.composer();
    SessionComposer {
        // With the host out of reach the phase is the last one heard, not
        // what the agent is doing: no clock counts a turn that may be over.
        activity: match mode {
            Composer::Waiting(Waiting::Detached) => None,
            _ => crate::fleet::projection::activity(state),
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
        .filter(|row| !row.entry.continuation)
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
    /// Its answer was lost, and catching up found it neither queued nor in
    /// the transcript: only the person can say whether to send it again or
    /// discard it.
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RefusedPrompt {
    pub input_id: wire::ByteKey,
    pub reason: Refusal,
}

/// A message whose answer was lost is looked for in the chat once that is
/// current, which it soon is by itself, but for one in a sandbox that sleeps.
pub(super) fn looked_for(state: &SessionState) -> bool {
    !state.caught_up() && !state.wakes()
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
        // Sent before the chat ever streamed, a new agent's first message
        // is going with the create, not waiting for the agent's host.
        let waiting = Underway::Sending {
            // A sandbox is not down: the prompt wakes it.
            waiting: !caught_up && !state.never_streamed() && !state.wakes(),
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
            InputState::Uncertain if looked_for(state) => sending.push(prompt(place, waiting)),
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

/// One of the agent's commands matching the word a draft ends in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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
/// ignoring case, or by prefix after a plugin's namespace; a name typed in
/// full comes first, so that picking it never takes a longer one. `commands` is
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
    let mut matches: Vec<_> = commands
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
        .collect();
    matches.sort_by_key(|one| one.command.name.to_lowercase() != word);
    matches
}

fn name_matches(name: &str, word: &str) -> bool {
    let name = name.to_lowercase();
    name.starts_with(word)
        || name
            .split_once(':')
            .is_some_and(|(_, after)| after.starts_with(word))
}
