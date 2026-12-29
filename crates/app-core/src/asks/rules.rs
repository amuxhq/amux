use std::collections::BTreeMap;

use ui_state::{InputState, RefusalReason};
use wire::Input;

use super::ask::{Answer, AskBody};
use super::view::opens_here;
use super::{
    AskField, Asks, AsksAct, Entered, Given, Keys, NotTaken, Questions, SetUpCame, SetUpGiven,
    Writing,
};
use crate::act::FieldId;
use crate::approvals::{self, KeyUse, asked};
use crate::kit::{ChatId, Cx, Effect, Field, KeysTarget, Ms, Offer, Shared, Told, Words};
use crate::sandboxes::chat::{in_sandbox, offline};
use crate::sandboxes::{proposal, words};
use crate::{
    Act, AskCard, AskDraft, AskEvent, AskMode, AskSpec, AskSpecBody, AskSubmit, AskTransition,
    CardState, ChoiceOutcome, FormValue, StepAdvance, ask_card, ask_draft_init, ask_reduce,
    ask_submit_input,
};

/// How long an ask stands with no key pressed before Return or Escape
/// answers it. Every key starts the wait again, so steady typing never
/// answers what was not read.
pub(super) const QUIET_MS: Ms = 500;
/// How long after the last letter somebody may still be thinking of the next,
/// though nothing is written.
pub(super) const WRITING_MS: Ms = 3_000;

impl Asks {
    pub fn act(&mut self, chat: &ChatId, act: AsksAct, way: Questions, cx: &mut Cx<'_>) {
        if act == AsksAct::StopKeys {
            self.using.stop(chat, cx);
            return;
        }
        let Some(card) = self.card(chat, cx.told()) else {
            return;
        };
        let takes = answerable(&card) && !reaches_nobody(chat, &card, cx.told());
        match act {
            AsksAct::StopKeys => {}
            AsksAct::ChooseKey { ref ask, .. }
            | AsksAct::PickKey { ref ask, .. }
            | AsksAct::TickKey { ref ask }
            | AsksAct::GetKey { ref ask, .. } => {
                if *ask == card.key && takes {
                    self.using.act(chat, &act, cx);
                }
            }
            AsksAct::Typed {
                ask,
                field: AskField::Key(slot, line),
                edit,
            } => {
                if ask == card.key && takes {
                    self.using.typed(chat, (slot, line), edit, cx);
                }
            }
            AsksAct::KeyPressed => {
                if let Some(entered) = &mut self.entered
                    && matches!(entered.keys, Keys::Quiet(_))
                {
                    entered.keys = Keys::Quiet(cx.now);
                }
            }
            AsksAct::Key { ask, key } => {
                let Some(view) = self.view(chat, way, cx.told()) else {
                    return;
                };
                if ask == card.key
                    && view.takes_keys
                    && let Offer::Ready(Act::Asks(_, act)) = view.answer(key)
                {
                    self.act(chat, act.clone(), way, cx);
                }
            }
            AsksAct::TurnTo { ask } => {
                if let Some(entered) = self.entered.as_mut().filter(|_| ask == card.key) {
                    entered.turn_to();
                }
            }
            AsksAct::Arrow {
                ask,
                question,
                back,
            } => {
                let Some(entered) = self.entered.as_mut().filter(|_| ask == card.key) else {
                    return;
                };
                entered.turn_to();
                let question = question.unwrap_or(entered.question);
                let next = next_option(&card, &entered.draft, question, back);
                if let Some(option) = next.filter(|_| takes) {
                    let event = AskEvent::ToggleOption {
                        question,
                        option,
                        auto_advance: false,
                        advance: StepAdvance::NextUnanswered,
                    };
                    self.change(chat, &card, event, cx);
                }
            }
            AsksAct::Do { ask, event } => {
                // It would put skips in the place of answers.
                let over_answers = event == AskEvent::SkipAllQuestions
                    && self.entered.as_ref().is_some_and(Entered::answered_any);
                if ask == card.key && takes && !over_answers {
                    self.change(chat, &card, event, cx);
                }
            }
            AsksAct::Refuse { ask, choice } => {
                let Some(entered) = self.entered.as_mut().filter(|_| ask == card.key) else {
                    return;
                };
                let Some(refusal) = card.choices.get(choice as usize) else {
                    return;
                };
                if !takes {
                    return;
                }
                let event = if refusal.takes_note {
                    entered.refusing = Some(choice);
                    AskEvent::OpenDenyNote
                } else {
                    AskEvent::ConfirmDeny(choice)
                };
                self.change(chat, &card, event, cx);
            }
            AsksAct::Typed { ask, field, edit } => {
                let Some(entered) = self.entered.as_mut().filter(|_| ask == card.key) else {
                    return;
                };
                let Some(held) = entered.fields.get_mut(&field) else {
                    return;
                };
                held.edit(edit);
                let text = held.words().text.clone();
                let event = match field {
                    AskField::Note => AskEvent::SetNote(text),
                    AskField::Reply => AskEvent::SetReply(text),
                    AskField::Other(question) => AskEvent::SetOther { question, text },
                    AskField::QuestionNote(question) => {
                        AskEvent::SetQuestionNote { question, text }
                    }
                    AskField::Form(field) => AskEvent::SetFormValue {
                        field,
                        value: FormValue::Text(text),
                    },
                    AskField::Key(..) => return,
                };
                self.change(chat, &card, event, cx);
            }
            AsksAct::OpenLink { ask } => {
                let url = opens_here(&card, chat, cx.told());
                if let Some(url) = url.filter(|_| ask == card.key && takes) {
                    cx.effect(Effect::OpenUrl(url));
                    self.change(chat, &card, AskEvent::MarkLinkOpened, cx);
                }
            }
            AsksAct::Resend { ask } => {
                let session = cx.told().session(chat);
                let given = session.and_then(|session| session.state().answering(&ask));
                if ask == card.key
                    && card.state == CardState::NotConfirmed
                    && let Some(given) = given.map(|given| given.input.clone())
                {
                    self.send(chat, &card, given, cx);
                }
            }
            AsksAct::Discard { ask } => {
                if ask == card.key && card.state == CardState::NotConfirmed {
                    forget_answer(chat, &card, cx);
                }
            }
        }
    }

    /// `guards` is whether this app can keep vaults on its device. Says why
    /// the last answer was turned away, when its ask had already
    /// closed and nothing else is left to say so.
    pub(crate) fn settle(
        &mut self,
        chat: &ChatId,
        way: Questions,
        open: bool,
        writing: Writing,
        guards: bool,
        cx: &mut Cx<'_>,
    ) -> Option<NotTaken> {
        self.hear_set_up(chat, cx);
        self.using.settle(chat, guards, cx);
        self.stand(chat, way, open, writing, cx);
        self.hear_given(chat, cx)
    }

    fn stand(
        &mut self,
        chat: &ChatId,
        way: Questions,
        open: bool,
        writing: Writing,
        cx: &mut Cx<'_>,
    ) {
        let Some(card) = self.card(chat, cx.told()) else {
            // One that is only not known to be open any more still may be.
            let current = cx.told().session(chat);
            if current.is_some_and(|session| session.state().caught_up()) {
                self.entered = None;
            }
            return;
        };
        if card.state == CardState::Dismissed {
            self.entered = None;
            return;
        }
        let held = self.entered.take();
        let held = held.filter(|held| held.draft.ask_key == card.key);
        // The keyboard may be on an ask because it was on the one before.
        let came = held.is_none();
        let entered = self
            .entered
            .insert(held.unwrap_or_else(|| Entered::new(&card, way)));
        // A client that says what has the keyboard has said whether it is
        // the ask.
        if let Some(at) = cx.keys().at() {
            let on = is_on(at, chat, &card.key);
            if on && !entered.turned && !came {
                entered.turn_to();
            }
            entered.turned = on;
        }
        let writes = !entered.turned && writing.words;
        let typed = writing.typed.filter(|_| !entered.turned);
        let thinks = typed.map(|typed| typed + WRITING_MS);
        let thinks = thinks.filter(|until| cx.now < *until);
        entered.keys = match entered.keys {
            _ if !open => Keys::Away,
            Keys::Away => Keys::Quiet(cx.now),
            _ if writes => Keys::Quiet(cx.now),
            Keys::Taken if thinks.is_some() => Keys::Quiet(cx.now),
            Keys::Quiet(since) if thinks.is_none() && cx.now >= since + QUIET_MS => Keys::Taken,
            keys => keys,
        };
        if let Keys::Quiet(since) = entered.keys
            && !writes
        {
            cx.wake(thinks.unwrap_or_default().max(since + QUIET_MS));
        }
    }

    fn hear_given(&mut self, chat: &ChatId, cx: &mut Cx<'_>) -> Option<NotTaken> {
        let Given { ask, input, .. } = self.given.as_ref()?;
        let state = cx.told().session(chat)?.state();
        let open = self
            .card(chat, cx.told())
            .is_some_and(|card| card.key == *ask);
        let given = state.input_state(input);
        let refused = match &given {
            Some(InputState::Rejected(why)) => Some(why.reason),
            _ => None,
        };
        // A sandbox that slept long comes back as a machine started afresh.
        // Its agent, which is not back yet or no longer asks, has not
        // exited: it is carrying on.
        let restarted = in_sandbox(chat, cx.told())
            && matches!(
                refused,
                Some(
                    RefusalReason::ClosedAsk
                        | RefusalReason::Exiting
                        | RefusalReason::Exited
                        | RefusalReason::AgentClosed
                )
            );
        if !restarted && (open || !state.caught_up() || given == Some(InputState::Sent)) {
            return None;
        }
        cx.discard(chat, input.clone());
        let words = self.given.take()?.words;
        match given? {
            InputState::Rejected(_) if restarted => Some(NotTaken::TooLate(words)),
            InputState::Rejected(why) if why.reason == RefusalReason::ClosedAsk => {
                Some(NotTaken::Refused(why))
            }
            _ => None,
        }
    }

    /// The fields that are there because the person asked for them: a note, or
    /// words in place of an answer.
    pub fn opened(&self, ask: &str) -> Vec<AskField> {
        let Some(entered) = self.entered.as_ref().filter(|_| self.stands(ask)) else {
            return Vec::new();
        };
        let said = match entered.draft.mode {
            AskMode::Normal => None,
            AskMode::DenyNote => Some(AskField::Note),
            AskMode::ReplyInstead => Some(AskField::Reply),
        };
        let notes = (0..).zip(&entered.draft.questions);
        let notes =
            notes.filter_map(|(at, item)| item.note_open.then_some(AskField::QuestionNote(at)));
        said.into_iter().chain(notes).collect()
    }

    /// Whether this is the ask that is being answered.
    pub fn stands(&self, ask: &str) -> bool {
        let entered = self.entered.as_ref();
        entered.is_some_and(|entered| entered.draft.ask_key == ask)
    }

    /// Whether words are still written in this ask: an answer on its way, or
    /// one that may not have arrived, has its fields shut.
    pub fn written_in(&self, chat: &ChatId, ask: &str, told: &Told) -> bool {
        self.stands(ask) && self.card(chat, told).is_some_and(|card| answerable(&card))
    }

    /// Whether one stands where the message would be written. What an agent
    /// that exited had asked is only a record.
    pub fn covers(&self, chat: &ChatId, told: &Told) -> bool {
        self.card(chat, told)
            .is_some_and(|card| card.state != CardState::Dismissed)
    }

    /// Whether an answer was begun and not sent: letting the chat go would
    /// lose it.
    pub fn half_written(&self) -> bool {
        self.entered.as_ref().is_some_and(Entered::begun) || self.using.begun()
    }

    /// Whether an answer about a key is on its way.
    pub(crate) fn key_under_way(&self) -> bool {
        self.using.under_way()
    }

    /// Keys the agent uses now.
    pub(crate) fn keys_in_use(&self, chat: &ChatId, told: &Told) -> Option<KeyUse> {
        approvals::in_use(chat, self.using.stopping(), told)
    }

    /// The ask that stands. What the agent waits for comes before a key it
    /// asks for and a setup it proposes, which it does not wait for, and those
    /// before a record of what nobody can answer any more.
    pub(super) fn card(&self, chat: &ChatId, told: &Told) -> Option<Shared<AskCard>> {
        if asked::typed(chat, told).is_some() {
            return self.using.card(chat, told).map(Shared::new);
        }
        let state = told.session(chat)?.state();
        let card = self
            .card
            .get(state.revision(), || ask_card(state).map(Shared::new));
        let card = (*card).clone();
        if card
            .as_ref()
            .is_some_and(|card| card.state != CardState::Dismissed)
        {
            return card;
        }
        let stands = |ask: &str| {
            let given = self.set_up.as_ref().filter(|given| given.ask == ask);
            match given.map(|given| &given.came) {
                None => CardState::Open,
                Some(SetUpCame::Sending(..) | SetUpCame::Kept) => CardState::Sending,
                Some(SetUpCame::NotKept(why)) => proposal::refused(why.clone()),
            }
        };
        let beside = (self.using.card(chat, told)).or_else(|| proposal::card(chat, told, stands));
        beside.map(Shared::new).or(card)
    }

    /// Keeps the person's answer to a proposed setup.
    fn answer_set_up(
        &mut self,
        chat: &ChatId,
        card: &AskCard,
        submit: &AskSubmit,
        cx: &mut Cx<'_>,
    ) {
        let AskBody::SetUp { repository, .. } = &card.body else {
            return;
        };
        let (answer, then) = match submit {
            AskSubmit::Choice { choice, .. } => {
                let Some(choice) = card.choices.get(*choice as usize) else {
                    return;
                };
                let Answer::SetUp(answer) = choice.answer else {
                    return;
                };
                let opens = matches!(choice.outcome, ChoiceOutcome::UseSetUpAndOpenPullRequest);
                (
                    answer,
                    opens.then(|| words::open_a_pull_request(repository)),
                )
            }
            AskSubmit::Reply { text, .. } => {
                (wire::SetUpAnswer::Replied, Some(text.trim().to_owned()))
            }
            AskSubmit::Questions { .. } | AskSubmit::Form { .. } => return,
        };
        let Some((sandbox_id, number)) = proposal::asked(chat, cx.told()) else {
            return;
        };
        let answer = wire::AnswerSetUpRequest {
            sandbox_id,
            number,
            answer: answer as i32,
        };
        let sent = cx.profile(&chat.profile).change(answer);
        self.set_up = Some(SetUpGiven {
            ask: card.key.clone(),
            came: SetUpCame::Sending(sent, then),
        });
    }

    fn hear_set_up(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let Some(given) = &mut self.set_up else {
            return;
        };
        let SetUpCame::Sending(sent, then) = &mut given.came else {
            return;
        };
        let Some(came) = cx.heard(sent) else { return };
        let then = then.take();
        given.came = match came {
            Ok(_) => SetUpCame::Kept,
            Err(why) => SetUpCame::NotKept(why.to_string()),
        };
        if let (SetUpCame::Kept, Some(text)) = (&given.came, then) {
            crate::composer::say(chat, text, cx);
        }
    }

    fn change(&mut self, chat: &ChatId, card: &AskCard, event: AskEvent, cx: &mut Cx<'_>) {
        let Some(entered) = &mut self.entered else {
            return;
        };
        let answers_in = match event {
            AskEvent::ToggleOption { question, .. } => Some(question),
            _ => None,
        };
        let AskTransition { draft, submit, .. } = ask_reduce(&card.spec(), &entered.draft, event);
        entered.draft = draft;
        if let Some(question) = answers_in {
            entered.question = question;
        }
        if entered.draft.mode != AskMode::DenyNote {
            entered.refusing = None;
        }
        entered.show_words();
        if let Some(submit) = submit {
            self.answer(chat, card, submit, cx);
        }
    }

    fn answer(&mut self, chat: &ChatId, card: &AskCard, submit: AskSubmit, cx: &mut Cx<'_>) {
        if proposal::is_one(&card.key) {
            self.answer_set_up(chat, card, &submit, cx);
            return;
        }
        if asked::is_one(&card.key) {
            let (outcome, then) = match submit {
                AskSubmit::Choice { choice, .. } => {
                    let choice = card.choices.get(choice as usize);
                    (choice.map(|choice| choice.outcome.clone()), None)
                }
                AskSubmit::Reply { text, .. } => {
                    (Some(ChoiceOutcome::NotNow), Some(text.trim().to_owned()))
                }
                AskSubmit::Questions { .. } | AskSubmit::Form { .. } => (None, None),
            };
            if let Some(outcome) = outcome {
                self.using.answer(chat, card, &outcome, then, cx);
            }
            return;
        }
        let Some(input) = ask_submit_input(card, &submit) else {
            return;
        };
        self.send(chat, card, input, cx);
    }

    fn send(&mut self, chat: &ChatId, card: &AskCard, input: Input, cx: &mut Cx<'_>) {
        forget_answer(chat, card, cx);
        let input = Input {
            input_id: cx.new_id(),
            ..input
        };
        let id = cx.send(chat, input);
        let words = self.entered.as_ref().map(|entered| entered.written(card));
        self.given = id.map(|input| Given {
            ask: card.key.clone(),
            input,
            words: words.unwrap_or_default(),
        });
    }
}

impl Entered {
    pub(super) fn new(card: &AskCard, way: Questions) -> Self {
        let spec = card.spec();
        let mut draft = ask_draft_init(&spec, None, way == Questions::Together).draft;
        if let AskSpecBody::Question(questions) = &spec.body {
            for (question, item) in questions.iter().zip(&mut draft.questions) {
                // On one card there is always room for another answer, and a
                // question with nothing to pick takes only that.
                let room = way == Questions::Together || question.options.is_empty();
                if question.allow_other && room {
                    item.other = Some(String::new());
                }
            }
        }
        let mut entered = Self {
            fields: fields_of(&spec, &draft),
            fresh: draft.clone(),
            draft,
            refusing: None,
            keys: Keys::Away,
            turned: false,
            question: 0,
        };
        entered.show_words();
        entered
    }

    /// Its keys are for it from now on.
    fn turn_to(&mut self) {
        self.turned = true;
        if self.keys != Keys::Away {
            self.keys = Keys::Taken;
        }
    }

    /// What was written in it, a line for each field; nothing that is
    /// hidden as it is typed.
    fn written(&self, card: &AskCard) -> String {
        let secret = |at: &u32| match &card.body {
            AskBody::Question(all) => all.get(*at as usize).is_some_and(|one| one.secret),
            _ => false,
        };
        let shown = self.fields.iter().filter(|(field, _)| match field {
            AskField::Other(at) => !secret(at),
            _ => true,
        });
        let words = shown.map(|(_, held)| held.words().text.trim().to_owned());
        let words: Vec<String> = words.filter(|words| !words.is_empty()).collect();
        words.join("\n")
    }

    /// Whether anything was entered.
    pub(super) fn begun(&self) -> bool {
        self.draft != self.fresh
    }

    /// Whether the person answered any of the questions, or said to skip it.
    pub(super) fn answered_any(&self) -> bool {
        self.draft.questions != self.fresh.questions
    }

    /// Has each field show what is held for it: picking an option takes back
    /// the other answer that was written.
    fn show_words(&mut self) {
        for (field, held) in &mut self.fields {
            let text = text_in(&self.draft, *field);
            if held.words().text != text {
                held.give(Words::plain(text));
            }
        }
    }
}

/// The fields an ask may come to have, each with nothing in it.
fn fields_of(spec: &AskSpec, draft: &AskDraft) -> BTreeMap<AskField, Field> {
    let mut fields = vec![AskField::Note, AskField::Reply];
    if let AskSpecBody::Question(questions) = &spec.body {
        let each = 0..questions.len() as u32;
        fields.extend(each.clone().map(AskField::Other));
        fields.extend(each.map(AskField::QuestionNote));
    }
    let typed = |(_, value): &(u32, &FormValue)| matches!(value, FormValue::Text(_));
    let form = (0..).zip(&draft.form_values).filter(typed);
    fields.extend(form.map(|(at, _)| AskField::Form(at)));
    fields
        .into_iter()
        .map(|field| (field, Field::default()))
        .collect()
}

fn text_in(draft: &AskDraft, field: AskField) -> &str {
    let question = |at: u32| draft.questions.get(at as usize);
    match field {
        AskField::Note => &draft.note,
        AskField::Reply => &draft.reply,
        AskField::Other(at) => question(at)
            .and_then(|item| item.other.as_deref())
            .unwrap_or_default(),
        AskField::QuestionNote(at) => question(at).map_or("", |item| &item.note),
        AskField::Form(at) => match draft.form_values.get(at as usize) {
            Some(FormValue::Text(text)) => text,
            _ => "",
        },
        AskField::Key(..) => "",
    }
}

/// Whether the keyboard is on this ask or a field of it.
fn is_on(at: &KeysTarget, chat: &ChatId, ask: &str) -> bool {
    match at {
        KeysTarget::Ask(on) => on == chat,
        KeysTarget::Field(FieldId::Ask(on, key, _)) => on == chat && key == ask,
        _ => false,
    }
}

/// The option an arrow goes to in a question of one answer, round from the
/// last to the first: another than is picked, or none.
fn next_option(card: &AskCard, draft: &AskDraft, question: u32, back: bool) -> Option<u32> {
    let AskSpecBody::Question(questions) = card.spec().body else {
        return None;
    };
    let asked = questions.get(question as usize)?;
    let options = asked.options.len() as u32;
    if asked.multi_select || options == 0 || draft.mode != AskMode::Normal {
        return None;
    }
    let picked = draft.questions.get(question as usize)?.picked.first();
    let next = match (picked, back) {
        (Some(at), false) => (at + 1) % options,
        (Some(at), true) => (at + options - 1) % options,
        (None, false) => 0,
        (None, true) => options - 1,
    };
    (Some(&next) != picked).then_some(next)
}

/// Whether the ask takes an answer now.
fn answerable(card: &AskCard) -> bool {
    matches!(card.state, CardState::Open | CardState::Rejected(_))
}

/// Whether what the agent asks can't be answered as its sandbox is on a
/// computer that is offline: like a message, the answer would go nowhere. A
/// setup it proposed is answered in the shared list, which needs no sandbox.
pub(super) fn reaches_nobody(chat: &ChatId, card: &AskCard, told: &Told) -> bool {
    !proposal::is_one(&card.key) && offline(chat, told).is_some()
}

/// Puts aside an answer that was refused, or that may not have arrived.
fn forget_answer(chat: &ChatId, card: &AskCard, cx: &mut Cx<'_>) {
    let session = cx.told().session(chat);
    let given = session.and_then(|session| session.state().answering(&card.key));
    let over = given
        .filter(|given| matches!(given.state, InputState::Rejected(_) | InputState::Uncertain));
    if let Some(id) = over.map(|given| given.id.clone()) {
        cx.discard(chat, id);
    }
}
