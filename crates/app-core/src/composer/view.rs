use ui_state::{Composer as Mode, InputId};
use ui_view::{
    CommandMatch, LimitReached, ProsePart, QueuedRow, ReviewChip, SentPrompt, SignInView, Underway,
};

use super::{Around, Composer, ComposerAct, Dictation, Notice, rules};
use crate::act::Gone;
use crate::kit::{ChatId, Given, Shared, Told};
use crate::message::{Chip, MessageAct};
use crate::{Act, Offer, Why};

/// How many commands are offered at once.
const COMMANDS: usize = 5;

/// The composer as every client draws it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ComposerView {
    /// What stands here, as the agent is: a field, or why there is none.
    pub mode: Mode,
    pub activity: Option<ui_state::Activity>,
    pub sign_in: Option<SignInView>,
    /// The usage limit that stopped the last turn. The composer still
    /// sends.
    pub limit: Option<LimitReached>,
    /// Absent where there is nowhere to write.
    pub field: Option<Given>,
    /// The files among the words, in order.
    pub chips: Vec<Chip>,
    /// Whether there are words or files: what a client shows in place of
    /// its prompt to write.
    pub blank: bool,
    pub send: Offer,
    /// For a client that takes Return while a file is being attached;
    /// disabled while it waits for one.
    pub send_once_attached: Offer,
    /// Starts an exited agent again with nothing to say.
    pub restart: Offer,
    /// Ends the turn under way, whatever is written meanwhile; in the chat of
    /// a subagent its parent runs, stops the subagent.
    pub stop: Offer,
    /// With nothing written, writes the chat's last message again.
    pub recall: Offer,
    /// The agent's commands that match what is being written, and what is
    /// written once one is picked.
    pub commands: Vec<CommandOffer>,
    /// The review comments that go with the next message.
    pub comments: Option<ReviewChip>,
    /// Messages the agent holds until its turn ends.
    pub queue: Shared<Vec<QueuedView>>,
    /// This client's messages on their way.
    pub underway: Shared<Vec<UnderwayView>>,
    pub dictation: Dictation,
    pub dictate: Offer,
    pub notice: Option<Notice>,
    pub put_away_notice: Offer,
    /// This device could not store what is written, so quitting now would
    /// lose it. It goes on trying.
    pub at_risk: bool,
}

/// What the lists are built from.
#[derive(Debug, PartialEq)]
pub(super) struct From {
    revision: u64,
    taking_back: Vec<InputId>,
    gone: Option<Gone>,
    restarting: bool,
}

/// What is built again only when the session says something, or a message is
/// taken back.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lists {
    queue: Shared<Vec<QueuedView>>,
    underway: Shared<Vec<UnderwayView>>,
    recalls: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CommandOffer {
    pub command: ui_view::CommandView,
    pub pick: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QueuedView {
    pub row: QueuedRow,
    pub withdraw: Offer,
    pub send_now: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct UnderwayView {
    pub prompt: SentPrompt,
    /// Both only for one that may not have arrived, and none to send again
    /// where nothing can be sent.
    pub resend: Offer,
    pub discard: Offer,
}

impl UnderwayView {
    pub fn words(&self) -> String {
        self.prompt
            .text
            .iter()
            .filter_map(ProsePart::source)
            .collect()
    }
}

impl Composer {
    /// Absent until the chat's own agent is known.
    pub fn view(&self, chat: &ChatId, around: &Around, told: &Told) -> Option<ComposerView> {
        let session = told.session(chat)?;
        let state = session.state();
        let of = |act: ComposerAct| Act::Composer(chat.clone(), act);
        let mode = state.composer();
        let writes = self.takes_words(chat, told);
        let here = around.gone.is_none();
        let send = self
            .send_offer(chat, around, told)
            .map(|()| of(ComposerAct::Send));
        let from = From {
            revision: state.revision(),
            taking_back: self.taking_back(),
            gone: around.gone,
            restarting: self.restarting.is_some(),
        };
        let lists = self.lists.get(from, || Lists {
            queue: Shared::new(queue(state, &self.taking_back(), around.gone, &of)),
            underway: Shared::new(self.underway(state, &mode, around.gone, &of)),
            recalls: rules::last_message(state).is_some(),
        });
        let shown = ui_view::composer(state);
        Some(ComposerView {
            activity: shown.activity,
            sign_in: ui_view::sign_in(state),
            limit: ui_view::limit_reached(state),
            field: writes.then(|| self.message.field().given()),
            chips: if writes {
                self.message.chips()
            } else {
                Vec::new()
            },
            blank: self.message.words().is_empty(),
            send_once_attached: match &send {
                Offer::Disabled(Why::StillAttaching) if self.waits_for_files() => send.clone(),
                Offer::Disabled(Why::StillAttaching) => {
                    Offer::Ready(of(ComposerAct::SendOnceAttached))
                }
                offer => offer.clone(),
            },
            send,
            restart: match (&mode, &self.restarting) {
                _ if !here => Offer::Hidden,
                (Mode::Resume, None) => Offer::Ready(of(ComposerAct::Restart)),
                (Mode::Resume, Some(_)) => Offer::Disabled(Why::Starting),
                _ => Offer::Hidden,
            },
            stop: match rules::stop(chat, told).map(|_| of(ComposerAct::Stop)) {
                stop if here => stop,
                _ => Offer::Hidden,
            },
            recall: match writes && here && lists.recalls && self.message.words().is_empty() {
                true => Offer::Ready(of(ComposerAct::Recall)),
                false => Offer::Hidden,
            },
            commands: if writes {
                self.commands(state, &of)
            } else {
                Vec::new()
            },
            comments: self.comments(around).map(|waiting| waiting.chip.clone()),
            queue: lists.queue.clone(),
            underway: lists.underway.clone(),
            dictation: self.dictation.clone(),
            dictate: match (writes && here, self.dictating()) {
                (false, _) => Offer::Hidden,
                (true, true) => Offer::Ready(of(ComposerAct::StopDictating)),
                (true, false) => Offer::Ready(of(ComposerAct::Dictate)),
            },
            put_away_notice: match &self.notice {
                Some(_) => Offer::Ready(of(ComposerAct::PutAwayNotice)),
                None => Offer::Hidden,
            },
            notice: self.notice.clone(),
            at_risk: self.draft.failed,
            mode,
        })
    }

    fn commands(
        &self,
        state: &ui_state::SessionState,
        of: &impl Fn(ComposerAct) -> Act,
    ) -> Vec<CommandOffer> {
        let written = &self.message.words().text;
        // Most words are not commands, and cost nothing here.
        if !written.contains(['/', '$']) {
            return Vec::new();
        }
        ui_view::command_matches(&ui_view::settings(state).commands, written)
            .into_iter()
            .take(COMMANDS)
            .map(|CommandMatch { command, picked }| CommandOffer {
                command,
                pick: Offer::Ready(of(ComposerAct::Write(MessageAct::Fill(picked)))),
            })
            .collect()
    }

    fn underway(
        &self,
        state: &ui_state::SessionState,
        mode: &Mode,
        gone: Option<Gone>,
        of: &impl Fn(ComposerAct) -> Act,
    ) -> Vec<UnderwayView> {
        let restarting = self.restarting.is_some();
        let prompts = ui_view::prompts_underway(state).into_iter();
        prompts
            .map(|prompt| {
                let id = prompt.input_id.clone();
                let lost = prompt.underway == Underway::MayNotHaveArrived;
                UnderwayView {
                    resend: match lost && gone.is_none() {
                        false => Offer::Hidden,
                        true if rules::may_resend(Some(mode), restarting) => {
                            Offer::Ready(of(ComposerAct::Resend(id.clone())))
                        }
                        true if restarting => Offer::Disabled(Why::Starting),
                        true => Offer::Hidden,
                    },
                    discard: match lost {
                        true => Offer::Ready(of(ComposerAct::Discard(id))),
                        false => Offer::Hidden,
                    },
                    prompt,
                }
            })
            .collect()
    }

    fn taking_back(&self) -> Vec<InputId> {
        let asked = self.withdrawing.iter().filter(|one| !one.unsure);
        asked.map(|one| one.target.clone()).collect()
    }
}

fn queue(
    state: &ui_state::SessionState,
    taking_back: &[InputId],
    gone: Option<Gone>,
    of: &impl Fn(ComposerAct) -> Act,
) -> Vec<QueuedView> {
    let rows = ui_view::queue_rows(state).into_iter();
    rows.map(|row| {
        let id = &row.input_id;
        let offer = |may: bool, act: ComposerAct| match may {
            _ if gone.is_some() => Offer::Hidden,
            true if taking_back.contains(&id.0) => Offer::Disabled(Why::Working),
            true => Offer::Ready(of(act)),
            false => Offer::Hidden,
        };
        QueuedView {
            withdraw: offer(row.can_withdraw, ComposerAct::Withdraw(id.clone())),
            send_now: offer(row.can_send_now, ComposerAct::SendNow(id.clone())),
            row,
        }
    })
    .collect()
}
