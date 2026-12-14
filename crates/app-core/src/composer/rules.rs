use ui_state::{Composer as Mode, InputOutcome, InputState, InputWhat, Refusal, RefusalReason};
use ui_view::{Act as KindAct, Slash, act_input};
use wire::{Attachment, Input, PromptInput, PromptSubmission, SendQueuedNow, WithdrawQueued};

use super::{
    Around, Commanding, Composer, ComposerAct, ComposerNews, Dictation, Notice, Parcel, Restarting,
    Withdrawing,
};
use crate::kit::{ChatId, Cx, Effect, FILE, Failure, Hearing, Ms, Told, Words};
use crate::message::{Message, MessageAct};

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
            ComposerAct::Write(MessageAct::Typed { .. }) | ComposerAct::PutAwayNotice
        );
        if around.gone.is_some() && !harmless {
            return news;
        }
        match act {
            ComposerAct::Write(act) => self.write(chat, act, cx, &mut news),
            ComposerAct::Send if self.may_send(chat, around, cx.told()) => {
                self.send(chat, around, cx, &mut news);
            }
            ComposerAct::Send => {}
            ComposerAct::SendOnceAttached if !self.message.attached() => self.once_attached = true,
            ComposerAct::SendOnceAttached => {
                return self.act(chat, ComposerAct::Send, around, cx);
            }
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
            ComposerAct::Resend(id) => self.resend(chat, id.0, cx, &mut news),
            ComposerAct::Discard(id) => cx.discard(chat, id.0),
            ComposerAct::Stop => {
                if can_stop(chat, cx.told()) {
                    let id = send_act(chat, KindAct::Interrupt, cx);
                    self.asked.extend(id);
                }
            }
            ComposerAct::Dictate => {
                if self.takes_words(chat, cx.told()) && !self.dictating() {
                    self.dictation = Dictation::Starting;
                    self.dictated_onto = Some(self.message.words().clone());
                    cx.effect(Effect::Listen);
                }
            }
            ComposerAct::StopDictating => self.stop_dictating(cx),
            ComposerAct::PutAwayNotice => self.notice = None,
        }
        news
    }

    /// What was said in the composer's place was not taken.
    pub fn turned_away(&mut self, why: Refusal) {
        self.notice = Some(Notice::NotSent(why));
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
        // The person writes over what was heard: their edit stands.
        if matches!(act, MessageAct::Typed { .. }) {
            self.stop_dictating(cx);
        }
        if matches!(act, MessageAct::Quote { .. } | MessageAct::Refer { .. }) {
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

    pub(super) fn mode(&self, chat: &ChatId, told: &Told) -> Option<Mode> {
        Some(told.session(chat)?.state().composer())
    }

    /// Whether there is anywhere to write: not in a chat only its parent
    /// speaks to, nor in one nothing can reopen.
    pub(super) fn takes_words(&self, chat: &ChatId, told: &Told) -> bool {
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

    fn may_send(&self, chat: &ChatId, around: &Around, told: &Told) -> bool {
        matches!(self.mode(chat, told), Some(Mode::Send | Mode::Resume))
            && self.has_message(around)
            && self.message.attached()
            && self.restarting.is_none()
            && self.commanding.is_none()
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
        let running = self.mode(chat, cx.told()) == Some(Mode::Send);
        if self.message.words().text.starts_with('/') && self.command(chat, running, cx, news) {
            return;
        }
        let comments = self
            .comments(around)
            .map(|waiting| waiting.attachment.clone());
        let prompt = with_comments(self.message.prompt(), comments.clone());
        // Checked once more: a file may have been put in while the agent
        // took images, or come with words put back.
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        if ui_view::untaken(session.state(), &prompt.attachments).is_some() {
            self.notice = Some(Notice::NotSent(Refusal::of(RefusalReason::Unsupported)));
            return;
        }
        let id = if !running {
            self.restart(chat, Some(prompt), cx)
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
        self.carried = id.zip(comments);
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
        match ui_view::slash(session.state(), &typed.text) {
            Slash::Prompt => return false,
            Slash::Pick(command) if !running => self.notice = Some(Notice::NotRunning(command)),
            Slash::Pick(command) => {
                self.message.field_mut().clear();
                news.push(ComposerNews::Pick(command));
            }
            Slash::Set(_) if !running => {
                let effort = typed.text.trim_start_matches('/').starts_with("effort");
                self.notice = Some(Notice::NotRunning(if effort {
                    ui_view::ClientCommand::Effort
                } else {
                    ui_view::ClientCommand::Model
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

    /// Starts the exited agent again. The words stay in the field until
    /// that has worked.
    fn restart(
        &mut self,
        chat: &ChatId,
        prompt: Option<PromptInput>,
        cx: &mut Cx<'_>,
    ) -> Option<Vec<u8>> {
        let id = prompt.as_ref().map(|_| cx.new_id());
        let initial_prompt = prompt.zip(id.clone()).map(|(prompt, input_id)| {
            show_prompt(chat, &input_id, prompt.clone(), cx);
            PromptSubmission {
                input_id,
                prompt: Some(prompt),
                experimental: Default::default(),
            }
        });
        let outcome = cx.agent(chat).change(wire::ResumeAgentRequest {
            initial_prompt,
            ..Default::default()
        });
        self.restarting = Some(Restarting {
            with: id.clone().map(|id| (id, self.message.words().clone())),
            outcome,
        });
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
        let already = self.withdrawing.iter().any(|one| one.target == target);
        if already || !state.can_send() {
            return;
        }
        let (text, attachments) = (row.entry.text.clone(), row.entry.attachments.clone());
        let back = KindAct::Withdraw(WithdrawQueued {
            queued_input_id: target.clone(),
        });
        if let Some(id) = send_act(chat, back, cx) {
            self.withdrawing.push(Withdrawing {
                id,
                target,
                text,
                attachments,
            });
        }
    }

    fn resend(
        &mut self,
        chat: &ChatId,
        id: Vec<u8>,
        cx: &mut Cx<'_>,
        news: &mut Vec<ComposerNews>,
    ) {
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let state = session.state();
        let Some(sent) = state.inputs().get(&id) else {
            return;
        };
        let InputWhat::Prompt { text, attachments } = sent.what.clone() else {
            return;
        };
        let prompt = PromptInput { text, attachments };
        match state.composer() {
            Mode::Send => {
                cx.discard(chat, id);
                send_act(chat, KindAct::Prompt(prompt), cx);
            }
            Mode::Resume if self.restarting.is_none() => {
                cx.discard(chat, id);
                self.restart(chat, Some(prompt), cx);
            }
            _ => return,
        }
        news.push(ComposerNews::Sent);
    }

    // --- after every step ---------------------------------------------------

    pub fn settle(&mut self, chat: &ChatId, around: &Around, cx: &mut Cx<'_>) -> Vec<ComposerNews> {
        let mut news = Vec::new();
        let made = made(chat, cx.told());
        if let Some(unattached) = self.message.store(made.then_some(chat), cx) {
            self.notice = Some(Notice::NotAttached(unattached));
        }
        if made {
            self.send_parcels(chat, cx);
        }
        self.hear_refused(chat, cx);
        self.hear_withdrawn(chat, cx);
        self.hear_restart(chat, cx);
        self.hear_command(chat, cx);
        self.hear_comments(chat, around, cx);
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
        } else if self.once_attached && self.message.attached() {
            self.once_attached = false;
            if self.may_send(chat, around, cx.told()) {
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
            let prompt = with_comments(parcel.message.prompt(), parcel.comments);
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

    /// A message waiting here for its agent to be started.
    pub fn parcel(&self, id: &[u8]) -> Option<&Message> {
        let parcel = self.parcels.iter().find(|parcel| parcel.id == id);
        parcel.map(|parcel| &parcel.message)
    }

    /// The agent was not made. What was written for it, for whoever was
    /// starting it to put back.
    pub fn give_up(&mut self, cx: &mut Cx<'_>) -> Message {
        let mut left = self.message.take(cx);
        for parcel in std::mem::take(&mut self.parcels).into_iter().rev() {
            left.put_back_message(parcel.message);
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
        self.withdrawing.retain(|one| {
            match state.input_state(&one.id) {
                Some(InputState::Sent | InputState::Queued) => return true,
                Some(InputState::Uncertain) if !state.caught_up() => return true,
                Some(InputState::Settled) => {
                    back.push((one.text.clone(), one.attachments.clone()));
                }
                // The answer was lost, and the chat is current again:
                // where the message is now says what happened.
                Some(InputState::Uncertain) => {
                    let waits = state
                        .queue()
                        .iter()
                        .any(|row| row.entry.input_id == one.target);
                    let taken = state.transcript().key_for_input(&one.target).is_some();
                    if waits {
                        notice = Some(Notice::NotConfirmed);
                    } else if taken {
                        notice = Some(Notice::NoLongerWaiting);
                    } else {
                        back.push((one.text.clone(), one.attachments.clone()));
                    }
                }
                Some(InputState::Rejected(why)) => notice = Some(no_longer(why)),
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
                if let Some((id, typed)) = with {
                    cx.sent(chat, id, accepted());
                    self.gone(&typed, cx);
                }
            }
            // It may have started, and have the message: the chat looks for
            // it once current, and the words are there to send again.
            Err(Failure::Unsure(_)) => match with {
                Some((id, typed)) => {
                    cx.sent(chat, id, InputOutcome::Lost);
                    self.gone(&typed, cx);
                }
                None => self.notice = Some(Notice::NotConfirmed),
            },
            Err(why) => {
                if let Some((id, _)) = with {
                    cx.discard(chat, id);
                }
                self.notice = Some(Notice::NotRestarted(why.to_string()));
            }
        }
    }

    /// What was typed has gone somewhere else, unless it was changed since.
    fn gone(&mut self, typed: &Words, cx: &mut Cx<'_>) {
        if self.message.words() == typed {
            self.message.take(cx).let_go(cx);
            self.draft.save_at = Some(cx.now);
        }
    }

    fn hear_command(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let landed = match &mut self.commanding {
            None => return,
            Some(Commanding::Setting { id, .. }) => {
                let state = cx.told().session(chat).map(|session| session.state());
                let landed = match state.and_then(|state| state.input_state(id)) {
                    Some(InputState::Sent | InputState::Queued) => return,
                    Some(InputState::Settled) => Ok(()),
                    Some(InputState::Rejected(why)) => Err(Notice::NotSent(why)),
                    Some(InputState::Uncertain) | None => Err(Notice::NotConfirmed),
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
            Ok(()) => self.gone(&typed, cx),
            Err(notice) => self.notice = Some(notice),
        }
    }

    /// Comments that went with a message show again once it is known that
    /// they did not go, or once its host lists others.
    fn hear_comments(&mut self, chat: &ChatId, around: &Around, cx: &Cx<'_>) {
        let Some((id, attachment)) = &self.carried else {
            return;
        };
        let state = cx.told().session(chat).map(|session| session.state());
        let hidden = match state.and_then(|state| state.input_state(id)) {
            Some(InputState::Sent) => true,
            Some(InputState::Queued | InputState::Settled) => around
                .comments
                .as_ref()
                .is_some_and(|waiting| waiting.attachment == *attachment),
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
        let written = self.message.kept();
        if written == *kept {
            self.draft.save_at = None;
            self.draft.failed = false;
            return;
        }
        let leaving = !around.open || !cx.facts().foreground;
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

    /// Whether forgetting this chat now would lose something.
    pub fn holds(&self) -> bool {
        let unkept = match &self.draft.kept {
            Some(kept) => self.message.kept() != *kept,
            None => !self.message.is_blank(),
        };
        unkept
            || self.draft.saving.is_some()
            || self.message.holds_files()
            || self.message.storing()
            || !self.parcels.is_empty()
            || self.restarting.is_some()
            || self.commanding.is_some()
            || !self.withdrawing.is_empty()
    }

    /// The last attempt to keep what is written failed, so quitting now
    /// would lose it.
    pub fn at_risk(&self) -> bool {
        self.draft.failed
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
            self.dictation = Dictation::Off;
            self.dictated_onto = None;
            cx.effect(Effect::StopListening);
        }
    }

    fn hearing(&mut self, hearing: Hearing) {
        // A last word from a microphone that was told to stop.
        if !self.dictating() {
            return;
        }
        match hearing {
            Hearing::Started => self.dictation = Dictation::Listening,
            Hearing::Heard(heard) => {
                let Some(onto) = &self.dictated_onto else {
                    return;
                };
                let space = onto.is_empty() || onto.text.ends_with(char::is_whitespace);
                let space = if space || heard.is_empty() { "" } else { " " };
                let text = format!("{}{space}{}", onto.text, heard.replace(FILE, ""));
                let words = Words::placed(&text, onto.files.iter().copied());
                self.message.field_mut().give(words);
            }
            Hearing::Ended => self.dictation = Dictation::Off,
            Hearing::Denied => self.dictation = Dictation::Denied,
            Hearing::Unavailable => self.dictation = Dictation::Unavailable,
        }
    }
}

/// Whether the agent exists at its host, rather than being started.
fn made(chat: &ChatId, told: &Told) -> bool {
    told.fleet_so_far(&chat.profile)
        .is_some_and(|fleet| fleet.listed(&chat.agent).is_some())
}

/// Whether there is a turn to end: one under way, or one waiting on a
/// question the stop would dismiss.
pub(super) fn can_stop(chat: &ChatId, told: &Told) -> bool {
    told.session(chat).is_some_and(|session| {
        let state = session.state();
        !state.native()
            && state.can_send()
            && (state.phase() == ui_state::PhaseView::Working
                || ui_view::ask_card(state).is_some_and(|card| card.stops_turn))
    })
}

fn input_of(chat: &ChatId, input_id: Vec<u8>, act: KindAct, told: &Told) -> Option<Input> {
    let kind = told.session(chat)?.state().kind();
    Some(Input::new(input_id, act_input(kind, act)?))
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

fn with_comments(mut prompt: PromptInput, comments: Option<Attachment>) -> PromptInput {
    if let Some(comments) = comments {
        prompt.text.push(FILE);
        prompt.attachments.push(comments);
    }
    prompt
}

pub(crate) fn accepted() -> InputOutcome {
    use wire::send_input_response::Of;
    InputOutcome::Reply(wire::SendInputResponse {
        of: Some(Of::Accepted(wire::Accepted { queued: false })),
    })
}

fn no_longer(why: Refusal) -> Notice {
    match why.reason {
        RefusalReason::NotQueued => Notice::NoLongerWaiting,
        _ => Notice::NotSent(why),
    }
}
