//! The setup an agent in a sandbox proposes, as a card its person answers
//! like any other question. amux asks it, not the agent's provider: the agent
//! works on meanwhile, and the answer is this device's to keep, whether the
//! sandbox is awake or not.

use std::collections::BTreeMap;

use ui_format::code::{LineKind, PatchHunk, PatchLine, changed_lines};
use ui_format::markdown::inline_runs;
use ui_state::{AgentKey, Refusal, RefusalReason, SetUpProposed};
use wire::{SandboxStatus, SetUpAnswer};

use super::{Known, words};
use crate::asks::ask::Answer;
use crate::feed::rows::{FileChangeView, FilePatch, FileRow, counts};
use crate::kit::{ChatId, Told};
use crate::{AskBody, AskCard, CardState, Choice, ChoiceOutcome, FileAdds};

/// How many lines of a script are shown on each side of a change to it.
const AROUND: usize = 1;

/// Every setup proposed that nobody has answered, by the agent that did.
pub(crate) fn proposed(known: Known<'_>) -> BTreeMap<AgentKey, SetUpProposed> {
    let of = |one: &SandboxStatus| {
        let agent = AgentKey {
            host: one.sandbox_id.clone(),
            agent: one.proposal.as_ref()?.agent_id.clone(),
        };
        let proposed = SetUpProposed {
            repository: words::repository(&one.repository).to_owned(),
            changes: changes(known, one),
        };
        Some((agent, proposed))
    };
    known.said.sandboxes.iter().filter_map(of).collect()
}

/// It is of a repository that starts some way already, or only adds to a file
/// it has.
fn changes(known: Known<'_>, one: &SandboxStatus) -> bool {
    let has_script = |proposal: &wire::SetUpProposal| proposal.script.is_some();
    let has_script = one.proposal.as_ref().is_some_and(has_script);
    known.script_of(&one.repository).is_some() || !has_script && !one.proposal_adds.is_empty()
}

/// The sandbox whose newest proposal is this chat's agent's, unanswered.
fn of<'a>(chat: &ChatId, told: &'a Told) -> Option<&'a SandboxStatus> {
    let sandbox = Known::of(&chat.profile, told)?.sandbox(&chat.agent.host)?;
    let proposal = sandbox.proposal.as_ref()?;
    (proposal.agent_id == chat.agent.agent).then_some(sandbox)
}

/// What an answer is to: the sandbox, and which of its proposals.
pub(crate) fn asked(chat: &ChatId, told: &Told) -> Option<(Vec<u8>, u32)> {
    let sandbox = of(chat, told)?;
    let number = sandbox.proposal.as_ref()?.number;
    Some((sandbox.sandbox_id.clone(), number))
}

/// Names the card of proposal `number`. Another proposal is another card.
fn key(number: u32) -> String {
    format!("set-up:{number}")
}

/// Whether `ask` names such a card.
pub(crate) fn is_one(ask: &str) -> bool {
    ask.starts_with("set-up:")
}

/// The card of the setup this chat's agent proposes. `state` is where the
/// card with this key is after the person acted.
pub(crate) fn card(
    chat: &ChatId,
    told: &Told,
    state: impl Fn(&str) -> CardState,
) -> Option<AskCard> {
    let sandbox = of(chat, told)?;
    let proposal = sandbox.proposal.as_ref()?;
    if proposal.script.is_none() && sandbox.proposal_adds.is_empty() {
        return None;
    }
    let known = Known::of(&chat.profile, told)?;
    let script = proposal.script.clone().unwrap_or_default();
    // Without one it only adds to files, and the script there is stays.
    let replaces = (proposal.script.as_ref()).and_then(|_| known.script_of(&sandbox.repository));
    let fleet = told.fleet_so_far(&chat.profile);
    let agent = fleet.and_then(|fleet| fleet.agent(&chat.agent));
    let file = |path: &str, new: &str, old: Option<&str>| {
        let hunks = match old {
            Some(old) => changed_lines(old, new, AROUND),
            None => whole(new),
        };
        let (added, removed) = counts(&hunks);
        (!hunks.is_empty()).then(|| FilePatch {
            file: Some(FileRow {
                path: path.to_owned(),
                change: FileChangeView::Edited,
                added,
                removed,
                line: None,
            }),
            hunks,
        })
    };
    let files = [
        file(
            ".agents/setup",
            &script.setup,
            replaces.map(|old| &*old.setup),
        ),
        file(
            ".agents/resume",
            &script.resume,
            replaces.map(|old| &*old.resume),
        ),
    ];
    let mut patch: Vec<FilePatch> = files.into_iter().flatten().collect();
    let only = match &mut patch[..] {
        [one] => one.file.take(),
        _ => None,
    };
    let changes = changes(known, sandbox);
    let repository = words::repository(&sandbox.repository);
    let here = fleet.and_then(|fleet| fleet.here());
    let this = here.and_then(|host| host.platform().this());
    let has_script = proposal.script.is_some();
    let choice = |outcome, answer| Choice::new(outcome, Answer::SetUp(answer));
    let key = key(proposal.number);
    Some(AskCard {
        kind: agent.map(|agent| agent.kind()).unwrap_or_default(),
        state: state(&key),
        key,
        item_key: String::new(),
        position: 1,
        count: 1,
        body: AskBody::SetUp {
            title: words::proposes(repository, changes),
            about: words::comes_of_it(repository, this.filter(|_| !changes)),
            repository: repository.to_owned(),
            changes,
            summary: proposal.summary.clone(),
            added: only.as_ref().map_or(0, |file| file.added),
            removed: only.as_ref().map_or(0, |file| file.removed),
            path: only.map(|file| file.path).unwrap_or_default(),
            patch,
            adds: (sandbox.proposal_adds.iter())
                .map(|added| FileAdds {
                    path: added.path.clone(),
                    said: inline_runs(&words::adds(&added.names)),
                })
                .collect(),
            warning: sandbox
                .outside_author
                .as_deref()
                .map(|author| inline_runs(&words::from_a_strangers_pull_request(author)))
                .unwrap_or_default(),
        },
        choices: [
            Some(Choice {
                primary: true,
                ..choice(ChoiceOutcome::UseSetUp, SetUpAnswer::Use)
            }),
            // A script can go in the repository, and what is added to a file
            // stays out of it.
            has_script.then(|| choice(ChoiceOutcome::UseSetUpAndOpenPullRequest, SetUpAnswer::Use)),
            Some(choice(ChoiceOutcome::DontUseSetUp, SetUpAnswer::DontUse)),
        ]
        .into_iter()
        .flatten()
        .collect(),
        reply_instead: true,
        stops_turn: false,
        default_to_no: false,
    })
}

/// A script as it is, with nothing marked.
fn whole(text: &str) -> Vec<PatchHunk> {
    let lines: Vec<PatchLine> = text
        .lines()
        .map(|text| PatchLine {
            number: None,
            kind: LineKind::Context,
            text: text.to_owned(),
        })
        .collect();
    match lines.is_empty() {
        true => Vec::new(),
        false => vec![PatchHunk { start: None, lines }],
    }
}

/// Why an answer was not kept, on its card.
pub(crate) fn refused(why: String) -> CardState {
    CardState::Rejected(Refusal {
        reason: RefusalReason::Unspecified,
        detail: Some(why),
    })
}

/// When new sandboxes started ready because of what this chat's agent
/// proposed, and of which repository.
pub(crate) fn ready(chat: &ChatId, told: &Told) -> Option<(String, i64)> {
    let sandbox = Known::of(&chat.profile, told)?.sandbox(&chat.agent.host)?;
    let ready = sandbox.set_up_ready.as_ref()?;
    let repository = words::repository(&sandbox.repository).to_owned();
    (ready.agent_id == chat.agent.agent).then_some((repository, ready.at_ms))
}
