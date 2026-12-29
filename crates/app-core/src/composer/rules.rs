use ui_state::{
    Composer as Mode, InputOutcome, InputState, InputWhat, ItemClass, PhaseView, Refusal,
    RefusalReason, SessionState, Waiting,
};
use wire::{Input, PromptInput, PromptSubmission, SendQueuedNow, WithdrawQueued};

use super::{
    Around, Carried, Commanding, Comments, Composer, ComposerAct, ComposerNews, Dictated,
    Dictation, First, Notice, Parcel, Restarting, Withdrawing,
};
use crate::asks::{NotTaken, Writing};
use crate::feed::inputs::Act as KindAct;
use crate::kit::{ChatId, Cx, Effect, FILE, Failure, Hearing, Ms, Offer, SystemPage, Told, Words};
use crate::message::{Message, MessageAct};
use crate::{Slash, Why, act_input};

/// How long after a change it is kept: soon enough that a crash costs a few
/// letters, and not at every letter.
const SAVE_AFTER_MS: Ms = 500;
/// How long after a failed attempt the next one is made.
const SAVE_AGAIN_MS: Ms = 5_000;

impl Composer {
    /// The person did something here. Every rule is checked again: what the
    /// screen offered may have changed as they pressed.
    pub fn act(
        &mut self,
        chat: &ChatId,
        act: ComposerAct,
        around: &Around,
        cx: &mut Cx<'_>,
    ) -> Vec<ComposerNews> {
        let mut news = Vec::new();
        // What was written to an agent that is gone can still be read,
        // copied and put away, and goes nowhere.
        let harmless = matches!(
            act,
            ComposerAct::Write(MessageAct::Typed { .. })
                | ComposerAct::CaretAway(_)
                | ComposerAct::Discard(_)
                | ComposerAct::PutAwayNotice
        );
        if around.gone.is_some() && !harmless {
            return news;
        }
        match act {
            ComposerAct::Write(act) => self.write(chat, act, cx, &mut news),
            ComposerAct::Send => {
                if self.may_send(chat, around, cx.told()) {
                    self.send(chat, around, cx, &mut news);
                }
            }
            ComposerAct::SendOnceAttached => match self.send_offer(chat, around, cx.told()) {
                Offer::Disabled(Why::StillAttaching) => self.once_attached = true,
                Offer::Ready(()) => self.send(chat, around, cx, &mut news),
                Offer::Hidden | Offer::Disabled(_) => {}
            },
            ComposerAct::Restart => {
                if self.mode(chat, cx.told()) == Some(Mode::Resume) && self.restarting.is_none() {
                    self.restart(chat, None, cx);
                }
            }
            ComposerAct::Withdraw(id) => self.withdraw(chat, id.0, cx),
            ComposerAct::SendNow(target) => {
                let now = KindAct::SendNow(SendQueuedNow {
                    queued_input_id: target.0,
                });
                let sends_now = cx.told().session(chat).is_some_and(|session| {
                    let state = session.state();
                    state.can_send() && state.capabilities().sends_now
                });
                if sends_now {
                    let id = send_act(chat, now, cx);
                    self.asked.extend(id);
                }
            }
            ComposerAct::Resend(id) => self.resend(chat, id.0, around, cx, &mut news),
            ComposerAct::Discard(id) => {
                if unconfirmed(chat, &id.0, cx.told()).is_some() {
                    cx.discard(chat, id.0);
                }
            }
            ComposerAct::Stop => {
                let session = cx.told().session(chat);
                if session.is_some_and(|session| turn_to_stop(session.state())) {
                    let id = send_act(chat, KindAct::Interrupt, cx);
                    self.asked.extend(id);
                }
            }
            ComposerAct::CaretAway(away) => self.caret_away = away,
            ComposerAct::Light(command) => self.lit = Some(command),
            ComposerAct::Recall => {
                let last = cx.told().session(chat);
                let last = last.and_then(|session| last_message(session.state()));
                if let Some(last) = last
                    && self.takes_words(chat, cx.told())
                    && self.message.words().is_empty()
                {
                    self.message.field_mut().give(Words::plain(last));
                }
            }
            ComposerAct::Dictate => {
                if self.takes_words(chat, cx.told()) && !self.dictating() {
                    self.dictation = Dictation::Starting;
                    self.dictated = Some(Dictated {
                        onto: self.message.words().clone(),
                        with: self.message.words().clone(),
                    });
                    cx.effect(Effect::Listen);
                }
            }
            ComposerAct::StopDictating => self.stop_dictating(cx),
            ComposerAct::OpenSettings => cx.effect(Effect::OpenSettings(SystemPage::App)),
            ComposerAct::PutAwayNotice => self.notice = None,
        }
        news
    }

    /// What was said in the composer's place was not taken.
    pub(crate) fn turned_away(&mut self, not: NotTaken) {
        self.notice = Some(match not {
            NotTaken::Refused(why) => Notice::NotSent(why),
            NotTaken::TooLate(words) => {
                // It can still be said, as a message.
                let held = self.message.words();
                if !words.is_empty() && held.is_empty() {
                    self.message.field_mut().give(Words::plain(words));
                }
                Notice::AnswerTooLate
            }
        });
    }

    fn write(
        &mut self,
        chat: &ChatId,
        act: MessageAct,
        cx: &mut Cx<'_>,
        news: &mut Vec<ComposerNews>,
    ) {
        if !self.takes_words(chat, cx.told()) {
            return;
        }
        self.typed = Some(cx.now);
        if matches!(
            act,
            MessageAct::Quote { .. } | MessageAct::Refer { .. } | MessageAct::After(_)
        ) {
            news.push(ComposerNews::TakeKeys);
        }
        let images = cx
            .told()
            .session(chat)
            .is_some_and(|session| session.state().capabilities().images);
        if let Some(unattached) = self.message.act(act, images, cx) {
            self.notice = Some(Notice::NotAttached(unattached));
        }
    }

    /// What the person is writing, for the ask that comes while they do.
    pub(crate) fn writing(&self, around: &Around) -> Writing {
        Writing {
            words: self.has_message(around),
            typed: self.typed,
        }
    }

    pub(super) fn mode(&self, chat: &ChatId, told: &Told) -> Option<Mode> {
        Some(told.session(chat)?.state().composer())
    }

    /// Whether there is anywhere to write: not in a chat only its parent
    /// speaks to, nor in one nothing can reopen.
    pub(crate) fn takes_words(&self, chat: &ChatId, told: &Told) -> bool {
        self.mode(chat, told)
            .is_some_and(|mode| !matches!(mode, Mode::Native { .. } | Mode::Ended))
    }

    /// What waits to go with the next message, unless one has it already.
    pub(super) fn comments<'a>(&self, around: &'a Around) -> Option<&'a super::Comments> {
        around.comments.as_ref().filter(|_| self.carried.is_none())
    }

    pub(super) fn has_message(&self, around: &Around) -> bool {
        !self.message.is_blank() || self.comments(around).is_some()
    }

    /// Whether what is written can go, or why not.
    pub(super) fn send_offer(&self, chat: &ChatId, around: &Around, told: &Told) -> Offer<(), Why> {
        if let Some(gone) = around.gone {
            return Offer::Disabled(Why::Gone(gone));
        }
        let read = |waiting: &Comments| waiting.attachment.is_some();
        Offer::Disabled(match self.mode(chat, told) {
            None | Some(Mode::Native { .. } | Mode::Ended) => return Offer::Hidden,
            Some(Mode::Waiting(waiting)) => Why::NotCurrent(waiting),
            Some(_) if around.offline.is_some() => Why::NotCurrent(Waiting::Detached),
            Some(Mode::Send | Mode::Resume) if self.restarting.is_some() => Why::Starting,
            Some(Mode::Send | Mode::Resume) if self.commanding.is_some() => Why::Working,
            Some(Mode::Send | Mode::Resume) if !self.has_message(around) => Why::NothingWritten,
            Some(Mode::Send | Mode::Resume)
                if !self.message.attached() || !self.comments(around).is_none_or(read) =>
            {
                Why::StillAttaching
            }
            Some(Mode::Send | Mode::Resume) => return Offer::Ready(()),
        })
    }

    fn may_send(&self, chat: &ChatId, around: &Around, told: &Told) -> bool {
        matches!(self.send_offer(chat, around, told), Offer::Ready(()))
    }

    pub(super) fn waits_for_files(&self) -> bool {
        self.once_attached
    }

    fn send(
        &mut self,
        chat: &ChatId,
        around: &Around,
        cx: &mut Cx<'_>,
        news: &mut Vec<ComposerNews>,
    ) {
        self.stop_dictating(cx);
        self.once_attached = false;
        self.notice = None;
        self.typed = None;
        let running = self.mode(chat, cx.told()) == Some(Mode::Send);
        if self.message.words().text.trim_start().starts_with('/')
            && self.command(chat, running, cx, news)
        {
            return;
        }
        let comments = self.comments(around).cloned();
        let prompt = with_comments(self.message.prompt(), &comments);
        // Checked once more: a file may have been put in while the agent
        // took images, or come with words put back.
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        if crate::untaken(session.state(), &prompt.attachments).is_some() {
            self.notice = Some(Notice::NotSent(Refusal::of(RefusalReason::Unsupported)));
            return;
        }
        if !running && self.message.holds_files() {
            // The agent starts with what it is sent, so its files are there
            // first, and it goes once they are.
            let unattached = self.message.store_again(chat, cx);
            self.once_attached = unattached.is_none();
            self.notice = unattached.map(Notice::NotAttached);
            return;
        }
        let id = if !running {
            let typed = Some(self.message.words().clone());
            let id = cx.new_id();
            self.restart(chat, Some(First { id, prompt, typed }), cx)
        } else if made(chat, cx.told()) && self.parcels.is_empty() && !self.message.holds_files() {
            self.message.take(cx).let_go(cx);
            send_act(chat, KindAct::Prompt(prompt), cx)
        } else {
            let id = cx.new_id();
            show_prompt(chat, &id, prompt, cx);
            let message = self.message.take(cx);
            self.parcels.push(Parcel {
                id: id.clone(),
                message,
                comments: comments.clone(),
            });
            Some(id)
        };
        // Kept as it now stands at once: these words have gone.
        self.draft.save_at = Some(cx.now);
        self.carried = carried(chat, id, comments, cx.told());
        news.push(ComposerNews::Sent);
    }

    /// A message that starts with "/" may be amux's own command, or one the
    /// agent does not run. Whether it was: anything else is words.
    fn command(
        &mut self,
        chat: &ChatId,
        running: bool,
        cx: &mut Cx<'_>,
        news: &mut Vec<ComposerNews>,
    ) -> bool {
        let Some(session) = cx.told().session(chat) else {
            return false;
        };
        let typed = self.message.words().clone();
        match crate::slash(session.state(), &typed.text) {
            Slash::Prompt => return false,
            Slash::Pick(command) | Slash::Unknown { command, .. } if !running => {
                self.notice = Some(Notice::NotRunning(command));
            }
            Slash::Pick(command) => {
                self.message.field_mut().clear();
                news.push(ComposerNews::Pick(command));
            }
            Slash::Set(_) if !running => {
                let effort = typed
                    .text
                    .trim_start()
                    .trim_start_matches('/')
                    .starts_with("effort");
                self.notice = Some(Notice::NotRunning(if effort {
                    crate::ClientCommand::Effort
                } else {
                    crate::ClientCommand::Model
                }));
            }
            Slash::Set(input) => {
                let id = cx.send(chat, input);
                self.commanding = id.map(|id| Commanding::Setting { id, typed });
            }
            Slash::Rename(name) if name.is_empty() => {
                self.message.field_mut().clear();
                news.push(ComposerNews::AskName);
            }
            Slash::Rename(name) => {
                let rename = wire::RenameAgentRequest {
                    name,
                    ..Default::default()
                };
                let outcome = cx.agent(chat).change(rename);
                self.commanding = Some(Commanding::Renaming { outcome, typed });
            }
            Slash::Refused {
                command,
                offered,
                hint,
            } => {
                self.notice = Some(Notice::NoSuchCommand {
                    command,
                    offered,
                    hint,
                });
            }
            Slash::Unknown {
                command,
                value,
                offered,
            } => {
                self.notice = Some(Notice::NoSuchValue {
                    command,
                    value,
                    offered,
                });
            }
        }
        true
    }

    /// Whether an exited agent is being started again with a message, whose
    /// words stay in the box until it answers.
    pub(crate) fn restarts_with_words(&self) -> bool {
        let restarting = self.restarting.as_ref();
        restarting.is_some_and(|restarting| restarting.with.is_some())
    }

    /// Starts the exited agent again. The words stay in the field until
    /// that has worked; `with` is the message it starts with.
    fn restart(&mut self, chat: &ChatId, with: Option<First>, cx: &mut Cx<'_>) -> Option<Vec<u8>> {
        let initial_prompt = with.as_ref().map(|first| {
            show_prompt(chat, &first.id, first.prompt.clone(), cx);
            PromptSubmission {
                input_id: first.id.clone(),
                prompt: Some(first.prompt.clone()),
                ..Default::default()
            }
        });
        let id = with.as_ref().map(|first| first.id.clone());
        let outcome = cx.agent(chat).change(wire::ResumeAgentRequest {
            initial_prompt,
            ..Default::default()
        });
        self.restarting = Some(Restarting { with, outcome });
        id
    }

    fn withdraw(&mut self, chat: &ChatId, target: Vec<u8>, cx: &mut Cx<'_>) {
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let state = session.state();
        let queue = state.queue();
        let Some(row) = queue.iter().find(|row| row.entry.input_id == target) else {
            return;
        };
        let mut asked = self.withdrawing.iter();
        let already = asked.any(|one| one.target == target && !one.unsure);
        if already || !state.can_send() {
            return;
        }
        let (text, attachments) = (row.entry.text.clone(), row.entry.attachments.clone());
        let turn = state.transcript().running_turn().map(|turn| turn.record.id);
        let back = KindAct::Withdraw(WithdrawQueued {
            queued_input_id: target.clone(),
        });
        if let Some(id) = send_act(chat, back, cx) {
            let before = self.withdrawing.iter().position(|one| one.target == target);
            let before = before.map(|at| self.withdrawing.remove(at));
            let again = before.is_some();
            if let Some(before) = before {
                cx.discard(chat, before.id);
            }
            self.withdrawing.push(Withdrawing {
                id,
                target,
                text,
                attachments,
                turn,
                unsure: false,
                again,
            });
        }
    }

    /// Sends a message again that may not have arrived, as the same message:
    /// an agent that has it does nothing more. Review comments it carried go
    /// as they now read, if they still wait.
    fn resend(
        &mut self,
        chat: &ChatId,
        id: Vec<u8>,
        around: &Around,
        cx: &mut Cx<'_>,
        news: &mut Vec<ComposerNews>,
    ) {
        let Some(mut prompt) = unconfirmed(chat, &id, cx.told()) else {
            return;
        };
        let mode = self.mode(chat, cx.told());
        if !may_resend(mode.as_ref(), self.restarting.is_some()) {
            return;
        }
        let mut comments = None;
        if take_comments(&mut prompt) {
            comments = self.comments(around).cloned();
            prompt = with_comments(prompt, &comments);
        }
        cx.discard(chat, id.clone());
        if prompt.text.is_empty() {
            // Comments alone, which wait no longer.
            return;
        }
        let id = match mode {
            Some(Mode::Resume) => {
                let typed = None;
                self.restart(chat, Some(First { id, prompt, typed }), cx)
            }
            _ => input_of(chat, id, KindAct::Prompt(prompt), cx.told())
                .and_then(|input| cx.send(chat, input)),
        };
        if comments.is_some() {
            self.carried = carried(chat, id, comments, cx.told());
        }
        news.push(ComposerNews::Sent);
    }

    // --- after every step ---------------------------------------------------

    pub fn settle(&mut self, chat: &ChatId, around: &Around, cx: &mut Cx<'_>) -> Vec<ComposerNews> {
        let mut news = Vec::new();
        let made = made(chat, cx.told());
        if let Some(unattached) = self.message.store(made.then_some(chat), cx) {
            self.notice = Some(Notice::NotAttached(unattached));
            // It waited to go with that file, so it does not go without.
            self.once_attached = false;
        }
        if made {
            self.send_parcels(chat, cx);
        }
        // A setting that did not take is said with the agent's settings.
        for unsent in cx.unsent(chat).into_iter().rev() {
            (self.message).put_back(&unsent.text, &unsent.attachments);
        }
        let session = cx.told().session(chat);
        let waiting: Vec<_> = session.map_or_else(Vec::new, |session| session.waiting().collect());
        if self.waiting != waiting {
            self.waiting = waiting;
            self.draft.save_at = Some(cx.now);
        }
        self.hear_refused(chat, cx);
        self.hear_withdrawn(chat, cx);
        self.hear_restart(chat, cx);
        self.hear_command(chat, cx);
        self.hear_comments(chat, around, cx);
        let dictated = self.dictated.as_ref();
        if dictated.is_some_and(|dictated| dictated.with != *self.message.words()) {
            // Words typed, put in or come back since would be lost under
            // what is heard next: they stand, and listening ends.
            self.stop_dictating(cx);
        }
        if self.dictating() {
            for hearing in cx.hearing() {
                self.hearing(hearing);
            }
        }
        if !around.open || around.covered || !cx.facts().foreground {
            self.stop_dictating(cx);
        }
        if !around.open {
            // They left: what waited for a file stays written here.
            self.once_attached = false;
        } else if self.once_attached {
            let offer = self.send_offer(chat, around, cx.told());
            self.once_attached = offer == Offer::Disabled(Why::StillAttaching);
            if offer == Offer::Ready(()) {
                self.send(chat, around, cx, &mut news);
            }
        }
        if made {
            self.keep(chat, around, cx);
        }
        news
    }

    /// Sends what was written while the agent was being started, in order,
    /// each once its files are there.
    fn send_parcels(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        while let Some(parcel) = self.parcels.first_mut() {
            if let Some(unattached) = parcel.message.store_whole(chat, cx) {
                // Never sent without its file: all of it comes back.
                let parcel = self.parcels.remove(0);
                cx.discard(chat, parcel.id);
                self.notice = Some(Notice::NotAttached(unattached));
                self.message.put_back_message(parcel.message);
                continue;
            }
            if parcel.message.holds_files() {
                return;
            }
            let parcel = self.parcels.remove(0);
            let prompt = with_comments(parcel.message.prompt(), &parcel.comments);
            if let Some(input) = input_of(chat, parcel.id, KindAct::Prompt(prompt), cx.told()) {
                cx.carry(chat, input);
            }
        }
    }

    /// The first message to an agent being started that has files with it:
    /// they are stored with the agent once there is one, and then it goes.
    pub fn first(&mut self, chat: &ChatId, id: Vec<u8>, message: Message, cx: &mut Cx<'_>) {
        show_prompt(chat, &id, message.prompt(), cx);
        self.parcels.insert(
            0,
            Parcel {
                id,
                message,
                comments: None,
            },
        );
    }

    /// Puts a message for this agent that came from elsewhere ahead of what
    /// is written.
    pub fn put_back(&mut self, message: Message) {
        self.message.put_back_message(message);
    }

    /// Puts in an attachment made elsewhere, such as a terminal's output.
    pub fn add(&mut self, attachment: wire::Attachment) {
        self.message.add(attachment);
    }

    /// What is written and not yet sent.
    pub fn written(&self) -> &Message {
        &self.message
    }

    /// A message waiting here for its agent to be started.
    pub fn parcel(&self, id: &[u8]) -> Option<&Message> {
        let parcel = self.parcels.iter().find(|parcel| parcel.id == id);
        parcel.map(|parcel| &parcel.message)
    }

    /// The agent did not come to be. What was written for it and it never
    /// took, for whoever was starting it to put back: all but its first
    /// message `first`, which they have.
    pub fn give_up(&mut self, chat: &ChatId, first: Option<&[u8]>, cx: &mut Cx<'_>) -> Message {
        let mut left = self.message.take(cx);
        let mut parcels = std::mem::take(&mut self.parcels);
        parcels.retain(|parcel| Some(&*parcel.id) != first);
        let session = cx.told().session(chat);
        let inputs = session
            .into_iter()
            .flat_map(|it| it.state().inputs().iter());
        let sent: Vec<_> = inputs
            .filter(|sent| Some(&*sent.id) != first)
            .filter(|sent| !parcels.iter().any(|parcel| parcel.id == sent.id))
            .filter(|sent| {
                matches!(
                    sent.state,
                    InputState::Sent | InputState::Queued | InputState::Uncertain
                )
            })
            .filter_map(|sent| match &sent.what {
                InputWhat::Prompt { text, attachments } => {
                    Some((text.clone(), attachments.clone()))
                }
                _ => None,
            })
            .collect();
        for parcel in parcels.into_iter().rev() {
            left.put_back_message(parcel.message);
        }
        for (text, attachments) in sent.into_iter().rev() {
            left.put_back(&text, &attachments);
        }
        self.let_go(cx);
        left
    }

    /// Takes back the words of every message the agent or its host refused.
    fn hear_refused(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let refused: Vec<_> = session
            .state()
            .inputs()
            .iter()
            .filter_map(|sent| match (&sent.what, &sent.state) {
                (InputWhat::Prompt { text, attachments }, InputState::Rejected(why)) => Some((
                    sent.id.clone(),
                    text.clone(),
                    attachments.clone(),
                    why.clone(),
                )),
                _ => None,
            })
            .collect();
        // The newest first, so the oldest ends up at the top.
        for (id, text, attachments, why) in refused.into_iter().rev() {
            self.message.put_back(&text, &attachments);
            self.notice = Some(Notice::NotSent(why));
            cx.discard(chat, id);
        }
    }

    fn hear_withdrawn(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let state = session.state();
        let mut back = Vec::new();
        let mut done = Vec::new();
        let mut notice = None;
        self.withdrawing.retain_mut(|one| {
            match state.input_state(&one.id) {
                Some(InputState::Sent | InputState::Queued) => return true,
                Some(InputState::Uncertain) if !state.caught_up() => return true,
                Some(InputState::Settled) => {
                    back.push((one.text.clone(), one.attachments.clone()));
                    let carried = self.carried.as_ref();
                    if carried.is_some_and(|carried| carried.id == one.target) {
                        self.carried = None;
                    }
                }
                Some(InputState::Rejected(why))
                    if !one.again || why.reason != RefusalReason::NotQueued =>
                {
                    notice = Some(no_longer(why));
                }
                // The answer was lost: where the message is says what
                // happened, now or once the chat has heard.
                Some(InputState::Uncertain | InputState::Rejected(_)) => {
                    let queue = state.queue();
                    let turn = state.transcript().running_turn().map(|turn| turn.record.id);
                    if queue.iter().any(|row| row.entry.input_id == one.target) {
                        if !one.unsure {
                            notice = Some(Notice::NotConfirmed);
                        }
                        one.unsure = true;
                        return true;
                    } else if state.transcript().key_for_input(&one.target).is_some() {
                        notice = Some(Notice::NoLongerWaiting);
                    } else if turn.is_some() && turn != one.turn {
                        // It may be what the agent works on, and not drawn
                        // yet.
                        return true;
                    } else {
                        back.push((one.text.clone(), one.attachments.clone()));
                    }
                }
                None => {}
            }
            done.push(one.id.clone());
            false
        });
        self.asked.retain(|id| {
            match state.input_state(id) {
                Some(InputState::Sent | InputState::Queued) => return true,
                Some(InputState::Uncertain) if !state.caught_up() => return true,
                Some(InputState::Rejected(why)) => notice = Some(no_longer(why)),
                Some(InputState::Uncertain) => notice = Some(Notice::NotConfirmed),
                Some(InputState::Settled) | None => {}
            }
            done.push(id.clone());
            false
        });
        if !back.is_empty() && self.notice == Some(Notice::NotConfirmed) {
            self.notice = None;
        }
        for (text, attachments) in back.into_iter().rev() {
            self.message.put_back(&text, &attachments);
        }
        for id in done {
            cx.discard(chat, id);
        }
        if notice.is_some() {
            self.notice = notice;
        }
    }

    fn hear_restart(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let Some(restarting) = &mut self.restarting else {
            return;
        };
        let Some(landed) = cx.heard(&mut restarting.outcome) else {
            return;
        };
        let with = self
            .restarting
            .take()
            .and_then(|restarting| restarting.with);
        match landed {
            Ok(answer) => {
                if let Some(agent) = answer.agent {
                    cx.agent_is(chat, agent);
                }
                if let Some(first) = with {
                    cx.sent(chat, first.id, accepted());
                    self.gone(first.typed.as_ref(), cx);
                }
            }
            // It may have started, and have the message: the chat looks for
            // it once current, and the words are there to send again.
            Err(Failure::Unsure(_)) => match with {
                Some(first) => {
                    cx.sent(chat, first.id, InputOutcome::Lost);
                    self.gone(first.typed.as_ref(), cx);
                }
                None => self.notice = Some(Notice::NotConfirmed),
            },
            Err(why) => {
                if let Some(first) = with {
                    cx.discard(chat, first.id);
                    if first.typed.is_none() {
                        let PromptInput {
                            text, attachments, ..
                        } = &first.prompt;
                        self.message.put_back(text, attachments);
                    }
                }
                self.notice = Some(Notice::NotRestarted(why.to_string()));
            }
        }
    }

    /// What was typed has gone somewhere else, unless it was changed since.
    fn gone(&mut self, typed: Option<&Words>, cx: &mut Cx<'_>) {
        if Some(self.message.words()) == typed {
            self.message.take(cx).let_go(cx);
            self.draft.save_at = Some(cx.now);
        }
    }

    fn hear_command(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let landed = match &mut self.commanding {
            None => return,
            Some(Commanding::Setting { id, .. }) => {
                let state = cx.told().session(chat).map(|session| session.state());
                let landed = match state.map(|state| state.input_state(id)) {
                    Some(Some(InputState::Sent | InputState::Queued)) => return,
                    Some(Some(InputState::Settled)) => Ok(()),
                    Some(Some(InputState::Rejected(why))) => Err(Notice::NotSent(why)),
                    Some(Some(InputState::Uncertain)) | None => Err(Notice::NotConfirmed),
                    // One before it did not take, which is said with the
                    // agent's settings: this one never went.
                    Some(None) => {
                        self.commanding = None;
                        return;
                    }
                };
                let id = id.clone();
                cx.discard(chat, id);
                landed
            }
            Some(Commanding::Renaming { outcome, .. }) => match cx.heard(outcome) {
                None => return,
                Some(Ok(_)) => Ok(()),
                Some(Err(Failure::Unsure(_))) => Err(Notice::NotConfirmed),
                Some(Err(why)) => Err(Notice::NotRenamed(why.to_string())),
            },
        };
        let Some(Commanding::Setting { typed, .. } | Commanding::Renaming { typed, .. }) =
            self.commanding.take()
        else {
            return;
        };
        match landed {
            Ok(()) => self.gone(Some(&typed), cx),
            Err(notice) => self.notice = Some(notice),
        }
    }

    /// Comments that went with a message show again once it is known that
    /// they did not go, or once its host lists others.
    fn hear_comments(&mut self, chat: &ChatId, around: &Around, cx: &Cx<'_>) {
        let Some(carried) = &self.carried else {
            return;
        };
        let Some(state) = cx.told().session(chat).map(|session| session.state()) else {
            self.carried = None;
            return;
        };
        let unchanged = around.comments.as_ref() == Some(&carried.comments);
        let hidden = match state.input_state(&carried.id) {
            Some(InputState::Sent) => true,
            Some(InputState::Queued) => unchanged,
            // A message that left the queue was taken or taken back, from
            // here or from another device. Taken, the chat draws it; until
            // then the agent may be starting the turn it opens, and the
            // queue empties before the message is drawn. Taken back, the
            // agent is still on the turn it waited behind, or on none.
            Some(InputState::Settled) => {
                let taken = state.holds_input(&carried.id);
                let turn = state.transcript().running_turn().map(|turn| turn.record.id);
                let starting = turn.is_some() && turn != carried.turn;
                unchanged && (taken || starting)
            }
            Some(InputState::Uncertain | InputState::Rejected(_)) | None => false,
        };
        if !hidden {
            self.carried = None;
        }
    }

    // --- keeping what is written --------------------------------------------

    /// Reads what was left here, then keeps each change shortly after it.
    fn keep(&mut self, chat: &ChatId, around: &Around, cx: &mut Cx<'_>) {
        let now = cx.now;
        if let Some(read) = cx.landed(&mut self.draft.reading) {
            match read {
                Ok(read) => {
                    let left = read.draft.unwrap_or_default();
                    if !left.text.is_empty() {
                        // It was written before anything typed since.
                        self.message.put_back(&left.text, &left.attachments);
                    }
                    self.draft.kept = Some(left);
                }
                Err(why) if why.may_pass() => self.draft.save_at = Some(now + SAVE_AGAIN_MS),
                Err(_) => self.draft.kept = Some(wire::Draft::default()),
            }
        }
        if let Some((saved, outcome)) = &mut self.draft.saving
            && let Some(landed) = cx.heard(outcome)
        {
            match landed {
                Ok(_) => {
                    self.draft.kept = Some(std::mem::take(saved));
                    self.draft.failed = false;
                    self.draft.save_at = None;
                }
                Err(_) => {
                    self.draft.failed = true;
                    self.draft.save_at = Some(now + SAVE_AGAIN_MS);
                }
            }
            self.draft.saving = None;
        }
        let Some(kept) = &self.draft.kept else {
            if self.draft.reading.is_none() && self.draft.save_at.is_none_or(|at| at <= now) {
                let asked = cx.copy(chat).ask(wire::GetDraftRequest::default());
                self.draft.reading = Some(asked);
                self.draft.save_at = None;
            }
            if let Some(at) = self.draft.save_at {
                cx.wake(at);
            }
            return;
        };
        if self.draft.saving.is_some() {
            return;
        }
        let written = self.kept();
        if written == *kept {
            self.draft.save_at = None;
            self.draft.failed = false;
            return;
        }
        let leaving = !around.open || cx.facts().leaving();
        let at = *self.draft.save_at.get_or_insert(now + SAVE_AFTER_MS);
        if at <= now || (leaving && !self.draft.failed) {
            let save = wire::UpdateDraftRequest {
                draft: Some(written.clone()),
                ..Default::default()
            };
            self.draft.saving = Some((written, cx.copy(chat).change(save)));
            self.draft.save_at = None;
        } else {
            cx.wake(at);
        }
    }

    /// Whether a message is being written, or something of one would be lost
    /// if the app started again now.
    pub fn half_written(&self) -> bool {
        !self.message.is_blank() || self.holds()
    }

    /// Whether something waits to be sent; not known before what was left
    /// here is read.
    pub fn drafted(&self) -> Option<bool> {
        let written = !self.message.is_blank();
        (written || self.draft.kept.is_some()).then_some(written)
    }

    /// Whether words are still to be handed to the daemon, which has not
    /// refused them.
    pub fn unsaved(&self, chat: &ChatId, told: &Told) -> bool {
        // Those for an agent being started are kept with its start.
        made(chat, told) && self.unkept() && !self.draft.failed
    }

    fn unkept(&self) -> bool {
        match &self.draft.kept {
            Some(kept) => self.kept() != *kept,
            None => !self.message.is_blank() || !self.waiting.is_empty(),
        }
    }

    /// What this device keeps: what is written, behind the messages that
    /// have not gone yet.
    fn kept(&self) -> wire::Draft {
        let written = self.message.kept();
        if self.waiting.is_empty() {
            return written;
        }
        let mut all = Message::default();
        all.put_back(&written.text, &written.attachments);
        for waiting in self.waiting.iter().rev() {
            all.put_back(&waiting.text, &waiting.attachments);
        }
        all.kept()
    }

    /// Whether forgetting this chat now would lose something.
    pub fn holds(&self) -> bool {
        self.unkept()
            || self.draft.saving.is_some()
            || self.message.holds_files()
            || self.message.storing()
            || !self.waiting.is_empty()
            || !self.parcels.is_empty()
            || self.restarting.is_some()
            || self.commanding.is_some()
            || !self.withdrawing.is_empty()
    }

    /// The agent is gone: nothing more is asked of it, and what was written
    /// to it is kept nowhere.
    pub fn let_go(&mut self, cx: &mut Cx<'_>) {
        self.stop_dictating(cx);
        self.message.let_go(cx);
        for parcel in &mut self.parcels {
            parcel.message.let_go(cx);
        }
        if let Some((_, outcome)) = self.draft.saving.take() {
            cx.let_go(outcome);
        }
        if let Some(restarting) = self.restarting.take() {
            cx.let_go(restarting.outcome);
        }
        if let Some(Commanding::Renaming { outcome, .. }) = self.commanding.take() {
            cx.let_go(outcome);
        }
    }

    // --- dictation ------------------------------------------------------------

    pub(super) fn dictating(&self) -> bool {
        matches!(self.dictation, Dictation::Starting | Dictation::Listening)
    }

    fn stop_dictating(&mut self, cx: &mut Cx<'_>) {
        if self.dictating() {
            cx.effect(Effect::StopListening);
        }
        self.heard_out(Dictation::Off);
    }

    fn hearing(&mut self, hearing: Hearing) {
        // A last word from a microphone that was told to stop.
        if !self.dictating() {
            return;
        }
        match hearing {
            Hearing::Started => self.dictation = Dictation::Listening,
            Hearing::Heard(heard) => {
                let Some(Dictated { onto, with }) = &mut self.dictated else {
                    return;
                };
                let space = onto.is_empty() || onto.text.ends_with(char::is_whitespace);
                let space = if space || heard.is_empty() { "" } else { " " };
                let text = format!("{}{space}{}", onto.text, heard.replace(FILE, ""));
                *with = Words::placed(&text, onto.files.iter().copied());
                self.message.field_mut().give(with.clone());
            }
            Hearing::Ended => self.heard_out(Dictation::Off),
            Hearing::Denied => self.heard_out(Dictation::Denied),
            Hearing::Unavailable => self.heard_out(Dictation::Unavailable),
        }
    }

    /// The platform no longer listens. What was heard stays.
    fn heard_out(&mut self, why: Dictation) {
        self.dictation = why;
        self.dictated = None;
    }
}

/// The comments that went with a message, and the turn it went during.
fn carried(
    chat: &ChatId,
    id: Option<Vec<u8>>,
    comments: Option<Comments>,
    told: &Told,
) -> Option<Carried> {
    let session = told.session(chat);
    let running = session.and_then(|session| session.state().transcript().running_turn());
    let turn = running.map(|turn| turn.record.id);
    id.zip(comments)
        .map(|(id, comments)| Carried { id, comments, turn })
}

/// Whether the agent exists at its host, rather than being started.
fn made(chat: &ChatId, told: &Told) -> bool {
    told.fleet_so_far(&chat.profile)
        .is_some_and(|fleet| fleet.listed(&chat.agent).is_some())
}

/// Whether there is a turn to end: one under way, or one waiting on a
/// question the stop would dismiss.
pub(super) fn turn_to_stop(state: &SessionState) -> bool {
    let turn = state.phase() == PhaseView::Working
        || crate::ask_card(state).is_some_and(|card| card.stops_turn);
    state.can_send() && turn
}

/// The newest message anybody wrote in the chat, without its files.
pub(super) fn last_message(state: &SessionState) -> Option<String> {
    let mut items = state.transcript().iter().rev();
    let last = items.find(|held| matches!(held.class, ItemClass::Prompt | ItemClass::Steer))?;
    Some(last.item.text.replace(FILE, "").trim().to_owned())
}

/// A message of this app's nobody knows the fate of, as it was sent.
fn unconfirmed(chat: &ChatId, id: &[u8], told: &Told) -> Option<PromptInput> {
    let state = told.session(chat)?.state();
    let sent = state.inputs().get(id)?;
    match (&sent.what, &sent.state) {
        (InputWhat::Prompt { text, attachments }, InputState::Uncertain)
            if !super::session::looked_for(state) =>
        {
            Some(PromptInput {
                text: text.clone(),
                attachments: attachments.clone(),
                experimental: Default::default(),
            })
        }
        _ => None,
    }
}

/// Whether a message can be sent again as the chat stands.
pub(super) fn may_resend(mode: Option<&Mode>, restarting: bool) -> bool {
    match mode {
        Some(Mode::Send) => true,
        Some(Mode::Resume) => !restarting,
        _ => false,
    }
}

fn input_of(chat: &ChatId, input_id: Vec<u8>, act: KindAct, told: &Told) -> Option<Input> {
    let kind = told.session(chat)?.state().kind();
    Some(Input::new(input_id, act_input(kind, act)?))
}

/// Sends the agent these words of its person's, from outside the message
/// being written.
pub(crate) fn say(chat: &ChatId, text: String, cx: &mut Cx<'_>) {
    let prompt = PromptInput {
        text,
        ..PromptInput::default()
    };
    send_act(chat, KindAct::Prompt(prompt), cx);
}

fn send_act(chat: &ChatId, act: KindAct, cx: &mut Cx<'_>) -> Option<Vec<u8>> {
    let id = cx.new_id();
    let input = input_of(chat, id, act, cx.told())?;
    cx.send(chat, input)
}

/// Draws a message as on its way that another call carries.
pub(crate) fn show_prompt(chat: &ChatId, id: &[u8], prompt: PromptInput, cx: &mut Cx<'_>) {
    if let Some(input) = input_of(chat, id.to_vec(), KindAct::Prompt(prompt), cx.told()) {
        cx.show_sending(chat, input);
    }
}

fn with_comments(mut prompt: PromptInput, comments: &Option<Comments>) -> PromptInput {
    if let Some(attachment) = comments.as_ref().and_then(|one| one.attachment.clone()) {
        prompt.text.push(FILE);
        prompt.attachments.push(attachment);
    }
    prompt
}

/// Takes the review comments [`with_comments`] put last out again. Whether
/// there were any.
fn take_comments(prompt: &mut PromptInput) -> bool {
    let last = prompt.attachments.last();
    let carried = last.is_some_and(|last| attachments::sent_review::entry(last).is_some());
    if carried {
        prompt.attachments.pop();
        prompt.text.pop();
    }
    carried
}

pub(crate) fn accepted() -> InputOutcome {
    use wire::send_input_response::Of;
    InputOutcome::Reply(wire::SendInputResponse {
        of: Some(Of::Accepted(wire::Accepted {
            queued: false,
            repeated: false,
        })),
    })
}

fn no_longer(why: Refusal) -> Notice {
    match why.reason {
        RefusalReason::NotQueued => Notice::NoLongerWaiting,
        _ => Notice::NotSent(why),
    }
}
