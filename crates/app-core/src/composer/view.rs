use ui_state::{Composer as Mode, InputId};
use ui_view::{CommandMatch, ProsePart, QueuedRow, SentPrompt, SignInView, Underway};

use super::{Around, Composer, ComposerAct, Dictation, Notice, rules};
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
    /// Absent where there is nowhere to write.
    pub field: Option<Given>,
    /// The files among the words, in order.
    pub chips: Vec<Chip>,
    /// Whether there are words or files: what a client shows in place of
    /// its prompt to write.
    pub blank: bool,
    pub send: Offer,
    /// For a client that takes Return while a file is being attached.
    pub send_once_attached: Offer,
    /// Starts an exited agent again with nothing to say.
    pub restart: Offer,
    /// Ends the turn under way.
    pub stop: Offer,
    /// The agent's commands that match what is being written, and what is
    /// written once one is picked.
    pub commands: Vec<CommandOffer>,
    /// How many review comments go with the next message.
    pub comments: Option<u32>,
    /// Messages the agent holds until its turn ends.
    pub queue: Shared<Vec<QueuedView>>,
    /// This client's messages on their way.
    pub underway: Shared<Vec<UnderwayView>>,
    pub dictation: Dictation,
    pub dictate: Offer,
    pub notice: Option<Notice>,
    pub put_away_notice: Offer,
}

/// What is built again only when the session says something, or a message is
/// taken back.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lists {
    queue: Shared<Vec<QueuedView>>,
    underway: Shared<Vec<UnderwayView>>,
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
    /// Both only for one that may not have arrived.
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
            .send_offer(&mode, around)
            .map(|()| of(ComposerAct::Send));
        let lists = self.lists.get((state.revision(), self.taking_back()), || {
            let queue = queue(state, &self.taking_back(), &of);
            Lists {
                queue: Shared::new(queue),
                underway: Shared::new(underway(state, &of)),
            }
        });
        let shown = ui_view::composer(state);
        Some(ComposerView {
            activity: shown.activity,
            sign_in: ui_view::sign_in(state),
            field: writes.then(|| self.message.field().given()),
            chips: if writes {
                self.message.chips()
            } else {
                Vec::new()
            },
            blank: self.message.words().is_empty(),
            send_once_attached: match &send {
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
            stop: if here && rules::can_stop(chat, told) {
                Offer::Ready(of(ComposerAct::Stop))
            } else {
                Offer::Hidden
            },
            commands: if writes {
                self.commands(state, &of)
            } else {
                Vec::new()
            },
            comments: self.comments(around).map(|waiting| waiting.count),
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
            mode,
        })
    }

    fn send_offer(&self, mode: &Mode, around: &Around) -> crate::kit::Offer<(), Why> {
        use crate::kit::Offer::{Disabled, Hidden, Ready};
        if let Some(gone) = around.gone {
            return Disabled(Why::Gone(gone));
        }
        match mode {
            Mode::Native { .. } | Mode::Ended => Hidden,
            Mode::Waiting(waiting) => Disabled(Why::NotCurrent(*waiting)),
            Mode::Send | Mode::Resume if self.restarting.is_some() => Disabled(Why::Starting),
            Mode::Send | Mode::Resume if self.commanding.is_some() => Disabled(Why::Working),
            Mode::Send | Mode::Resume if !self.has_message(around) => Disabled(Why::NothingWritten),
            Mode::Send | Mode::Resume if !self.message.attached() => Disabled(Why::StillAttaching),
            Mode::Send | Mode::Resume => Ready(()),
        }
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

    fn taking_back(&self) -> Vec<InputId> {
        self.withdrawing
            .iter()
            .map(|one| one.target.clone())
            .collect()
    }
}

fn queue(
    state: &ui_state::SessionState,
    taking_back: &[InputId],
    of: &impl Fn(ComposerAct) -> Act,
) -> Vec<QueuedView> {
    let rows = ui_view::queue_rows(state).into_iter();
    rows.map(|row| {
        let id = &row.input_id;
        let offer = |may: bool, act: ComposerAct| match may {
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

fn underway(state: &ui_state::SessionState, of: &impl Fn(ComposerAct) -> Act) -> Vec<UnderwayView> {
    let prompts = ui_view::prompts_underway(state).into_iter();
    prompts
        .map(|prompt| {
            let id = &prompt.input_id;
            let lost = prompt.underway == Underway::MayNotHaveArrived;
            let offer = |act: ComposerAct| match lost {
                true => Offer::Ready(of(act)),
                false => Offer::Hidden,
            };
            UnderwayView {
                resend: offer(ComposerAct::Resend(id.clone())),
                discard: offer(ComposerAct::Discard(id.clone())),
                prompt,
            }
        })
        .collect()
}
