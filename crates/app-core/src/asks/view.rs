use ui_state::Waiting;

use super::rules::reaches_nobody;
use super::{AnswerKey, AskField, Asks, AsksAct, Entered, Keys, Questions};
use crate::approvals::{KeyView, asked};
use crate::kit::{ChatId, Given, Shared, Told};
use crate::{
    Act, AskBody, AskCard, AskEvent, AskMode, AskViewState, CardState, ChoiceOutcome, FieldProblem,
    FormField, FormFieldKind, FormValue, Offer, QuestionAnswerSummary, StepAdvance, Why,
    ask_view_state,
};

/// What the agent asks, and every way to answer it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AsksView {
    pub card: Shared<AskCard>,
    pub mode: AskMode,
    /// The expected answer. Absent where none is to be led to: the ask is to
    /// be refused unless told otherwise, or it takes something else.
    pub main: Option<AnswerOffer>,
    /// The other answers that let the agent go on.
    pub others: Vec<AnswerOffer>,
    /// The answers that turn it down, each for a button of its own.
    pub refusals: Vec<AnswerOffer>,
    /// One button for them all, where there are several: it opens the step
    /// that has them and their note.
    pub refuse: Offer,
    /// While turning it down.
    pub note: Option<NoteView>,
    /// Writes to the agent in place of answering.
    pub reply: Offer,
    pub replying: Option<ReplyView>,
    pub switch: Option<SwitchView>,
    pub link: Option<LinkView>,
    pub questions: Option<QuestionsView>,
    /// One for each of a form's fields, in its order.
    pub form: Vec<FormFieldView>,
    /// What a key is asked for.
    pub key: Option<KeyView>,
    /// Out of the step the person is in, and no further.
    pub back: Offer,
    /// For an answer that may not have arrived.
    pub resend: Offer,
    pub discard: Offer,
    /// Whether a key may answer it. Until then an app says of each key that
    /// is pressed.
    pub takes_keys: bool,
    pub by_return: Offer,
    pub by_escape: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AnswerOffer {
    pub outcome: ChoiceOutcome,
    pub press: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteView {
    /// Absent where no refusal takes a note.
    pub field: Option<Given>,
    pub required: bool,
    /// The refusal the note goes with, and the others there are.
    pub send: AnswerOffer,
    pub others: Vec<AnswerOffer>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReplyView {
    pub field: Given,
    pub send: Offer,
}

/// What an approval does besides, which the person may choose: change the
/// agent's permission, or last for the whole session.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SwitchView {
    /// What the approval is with it on.
    pub with: ChoiceOutcome,
    pub on: bool,
    pub turn: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LinkView {
    /// The device whose own page it is, where that is not this one: it opens
    /// only in a browser there.
    pub only_on: Option<String>,
    pub open: Offer,
    pub opened: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuestionsView {
    /// The question in front, where they are put one after another.
    pub step: u32,
    /// All the answers are shown, before they go.
    pub reviewing: bool,
    /// Picking an option answers at once.
    pub picking_answers: bool,
    pub each: Vec<QuestionOffers>,
    /// Sends the answers. A question left unanswered goes as skipped.
    pub send: Offer,
    /// Only while nothing has been answered.
    pub skip_all: Offer,
    /// Shows all the answers before they go, where they are put one after
    /// another.
    pub review: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuestionOffers {
    pub options: Vec<PickOffer>,
    /// The option whose preview is shown.
    pub preview: Option<u32>,
    /// Another answer than the options, while there is room for one.
    pub other: Option<Given>,
    /// Makes that room, or takes it back.
    pub something_else: Offer,
    pub note: Option<Given>,
    pub add_note: Offer,
    pub summary: QuestionAnswerSummary,
    /// Puts this question in front.
    pub go: Offer,
    /// On to the next that is not answered, or to the review.
    pub next: Offer,
    /// Leaves this one unanswered; the others keep their answers.
    pub skip: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PickOffer {
    pub picked: bool,
    pub pick: Offer,
    /// Shows its preview without picking it.
    pub look: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FormFieldView {
    pub entry: FormEntry,
    /// What is wrong, once it is to be said.
    pub problem: Option<FieldProblem>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FormEntry {
    Text(Given),
    Toggle {
        on: bool,
        turn: Offer,
    },
    /// `none` takes back the one that is picked.
    OneOf {
        options: Vec<PickOffer>,
        none: Offer,
    },
    AnyOf {
        options: Vec<PickOffer>,
    },
}

impl AsksView {
    /// Every field of it on screen.
    pub fn fields(&self) -> Vec<(AskField, Given)> {
        let mut fields = Vec::new();
        let mut on = |field, given: Option<&Given>| {
            fields.extend(given.map(|given| (field, given.clone())));
        };
        let note = self.note.as_ref();
        on(AskField::Note, note.and_then(|note| note.field.as_ref()));
        on(AskField::Reply, self.replying.as_ref().map(|to| &to.field));
        let questions = self.questions.iter().flat_map(|all| &all.each);
        for (at, question) in (0..).zip(questions) {
            on(AskField::Other(at), question.other.as_ref());
            on(AskField::QuestionNote(at), question.note.as_ref());
        }
        for (at, field) in (0..).zip(&self.form) {
            if let FormEntry::Text(given) = &field.entry {
                on(AskField::Form(at), Some(given));
            }
        }
        for slot in self.key.iter().flat_map(|key| &key.slots) {
            for it in &slot.lines {
                on(AskField::Key(slot.at, it.line), Some(&it.given));
            }
        }
        fields
    }

    /// What a key does that nothing else on screen has a use for.
    pub(super) fn answer(&self, key: AnswerKey) -> &Offer {
        match (self.mode, key) {
            (AskMode::Normal, AnswerKey::Return) => match (&self.main, &self.questions) {
                (Some(main), _) => &main.press,
                (None, Some(questions)) => &questions.send,
                (None, None) => &Offer::Hidden,
            },
            (AskMode::Normal, AnswerKey::Escape) => {
                self.refusals.first().map_or(&Offer::Hidden, |no| &no.press)
            }
            (AskMode::DenyNote, AnswerKey::Return) => self
                .note
                .as_ref()
                .map_or(&Offer::Hidden, |note| &note.send.press),
            (AskMode::ReplyInstead, AnswerKey::Return) => self
                .replying
                .as_ref()
                .map_or(&Offer::Hidden, |reply| &reply.send),
            (AskMode::DenyNote | AskMode::ReplyInstead, AnswerKey::Escape) => &self.back,
        }
    }
}

/// The address a link leads to, where it leads anywhere from this device. A
/// page of the agent's own device is there only for a browser on it.
pub(super) fn opens_here(card: &AskCard, chat: &ChatId, told: &Told) -> Option<String> {
    let AskBody::Link {
        url, local_page, ..
    } = &card.body
    else {
        return None;
    };
    let here = !local_page || is_here(chat, told);
    (here && crate::feed::opens(url)).then(|| url.clone())
}

fn is_here(chat: &ChatId, told: &Told) -> bool {
    let fleet = told.fleet_so_far(&chat.profile);
    let here = fleet.and_then(|fleet| fleet.here());
    here.is_some_and(|here| here.host_id() == chat.agent.host)
}

/// Makes the offers of one ask, each as the ask now stands.
struct Offers<'a> {
    chat: &'a ChatId,
    card: &'a AskCard,
    /// Why nothing of it can be answered now.
    shut: Option<Why>,
}

impl Offers<'_> {
    fn act(&self, act: AsksAct) -> Act {
        Act::Asks(self.chat.clone(), act)
    }

    /// Something that counts as answering, unless `not` says why it cannot
    /// yet.
    fn unless(&self, not: Option<Why>, act: AsksAct) -> Offer {
        match &self.card.state {
            CardState::Dismissed => Offer::Hidden,
            CardState::Sending => Offer::Disabled(Why::Working),
            CardState::NotConfirmed => Offer::Disabled(Why::NotConfirmed),
            CardState::Open | CardState::Rejected(_) => match self.shut.clone().or(not) {
                Some(why) => Offer::Disabled(why),
                None => Offer::Ready(self.act(act)),
            },
        }
    }

    fn does(&self, event: AskEvent) -> Offer {
        self.does_unless(None, event)
    }

    fn does_unless(&self, not: Option<Why>, event: AskEvent) -> Offer {
        let ask = self.card.key.clone();
        self.unless(not, AsksAct::Do { ask, event })
    }

    fn refusal(&self, choice: u32) -> AnswerOffer {
        let ask = self.card.key.clone();
        AnswerOffer {
            outcome: self.card.choices[choice as usize].outcome.clone(),
            press: self.unless(None, AsksAct::Refuse { ask, choice }),
        }
    }
}

impl Asks {
    pub fn view(&self, chat: &ChatId, way: Questions, told: &Told) -> Option<AsksView> {
        let card = self.card(chat, told)?;
        let spec = card.spec();
        let of = Offers {
            chat,
            card: &card,
            shut: reaches_nobody(chat, &card, told).then_some(Why::NotCurrent(Waiting::Detached)),
        };
        // An ask that can only be read keeps nothing that was entered.
        let record;
        let entered = match &self.entered {
            Some(entered) => entered,
            None => {
                record = Entered::new(&card, way);
                &record
            }
        };
        let draft = &entered.draft;
        let state = ask_view_state(&spec, draft);
        let given = |field| entered.fields.get(&field).map(crate::kit::Field::given);

        let refuses = |(at, choice): (u32, &crate::Choice)| choice.refuses.then_some(at);
        let refusals: Vec<u32> = (0..).zip(&card.choices).filter_map(refuses).collect();
        let main = main(&card, &state);
        let of_a_key = asked::is_one(&card.key);
        let not_yet = match of_a_key {
            true => self.using.not_yet(chat, told),
            false => None,
        };
        let others = (0..).zip(&card.choices).filter(|(at, choice)| {
            !choice.refuses && Some(*at) != main.as_ref().map(|(at, ..)| *at)
        });
        let unconfirmed = card.state == CardState::NotConfirmed;
        let when = |so: bool, act: AsksAct| match so {
            true => Offer::Ready(of.act(act)),
            false => Offer::Hidden,
        };
        let ask = || card.key.clone();
        let mut view = AsksView {
            mode: state.mode,
            others: others
                .map(|(at, choice)| AnswerOffer {
                    outcome: choice.outcome.clone(),
                    press: of.does_unless(not_yet.clone(), AskEvent::Choose(at)),
                })
                .collect(),
            main: main.map(|(at, event, not)| AnswerOffer {
                outcome: card.choices[at as usize].outcome.clone(),
                press: of.does_unless(not.or(not_yet.clone()), event),
            }),
            refuse: match refusals.len() {
                0 | 1 => Offer::Hidden,
                _ => of.does(AskEvent::OpenDenyNote),
            },
            refusals: refusals.iter().map(|at| of.refusal(*at)).collect(),
            note: (state.mode == AskMode::DenyNote)
                .then(|| note(&of, &state, entered.refusing, given(AskField::Note)))
                .flatten(),
            reply: match card.reply_instead || matches!(card.body, AskBody::Question(_)) {
                true => of.does(AskEvent::OpenReply),
                false => Offer::Hidden,
            },
            replying: (state.mode == AskMode::ReplyInstead)
                .then(|| {
                    let blank = (!state.can_send_reply).then_some(Why::NothingWritten);
                    Some(ReplyView {
                        field: given(AskField::Reply)?,
                        send: of.does_unless(blank, AskEvent::SendReply),
                    })
                })
                .flatten(),
            switch: switch(&of, &state, draft),
            link: match &card.body {
                AskBody::Link { local_page, .. } => {
                    let name = || {
                        let fleet = told.fleet_so_far(&chat.profile)?;
                        Some(fleet.device_name(fleet.host(&chat.agent.host)?))
                    };
                    Some(LinkView {
                        only_on: (*local_page && !is_here(chat, told)).then(name).flatten(),
                        open: match opens_here(&card, chat, told) {
                            Some(_) => of.unless(None, AsksAct::OpenLink { ask: ask() }),
                            None => Offer::Hidden,
                        },
                        opened: draft.link_opened,
                    })
                }
                _ => None,
            },
            questions: questions(&of, &state, entered, way),
            form: match &card.body {
                AskBody::Form { fields, .. } => form(&of, fields, &state, entered),
                _ => Vec::new(),
            },
            key: (of_a_key)
                .then(|| self.using.view(chat, told, |act| of.unless(None, act)))
                .flatten(),
            back: match state.mode != AskMode::Normal || draft.reviewing || draft.step > 0 {
                true => of.does(AskEvent::StepBack),
                false => Offer::Hidden,
            },
            resend: when(unconfirmed, AsksAct::Resend { ask: ask() }),
            discard: when(unconfirmed, AsksAct::Discard { ask: ask() }),
            takes_keys: entered.keys == Keys::Taken,
            by_return: Offer::Hidden,
            by_escape: Offer::Hidden,
            card: card.clone(),
        };
        let by = |key| {
            let does = view.takes_keys && view.answer(key).ready().is_some();
            when(does, AsksAct::Key { ask: ask(), key })
        };
        (view.by_return, view.by_escape) = (by(AnswerKey::Return), by(AnswerKey::Escape));
        Some(view)
    }
}

/// The expected answer, what picks it, and why it cannot be given yet.
fn main(card: &AskCard, state: &AskViewState) -> Option<(u32, AskEvent, Option<Why>)> {
    if card.default_to_no {
        return None;
    }
    if let Some(permission) = &state.permission {
        let at = permission.primary?;
        return Some((at, AskEvent::Choose(at), None));
    }
    if let Some(plan) = &state.plan {
        return Some((plan.active_approve?, AskEvent::ApprovePlan, None));
    }
    if let Some(access) = &state.access {
        return Some((access.active_grant?, AskEvent::GrantAccess, None));
    }
    if let Some(link) = &state.link {
        let at = link.done?;
        return Some((at, AskEvent::Choose(at), None));
    }
    let form = state.form.as_ref()?;
    let not = (!form.can_submit).then_some(Why::NotFilledIn);
    Some((form.submit_choice?, AskEvent::SubmitForm, not))
}

fn note(
    of: &Offers<'_>,
    state: &AskViewState,
    refusing: Option<u32>,
    field: Option<Given>,
) -> Option<NoteView> {
    let deny = state.deny_note.as_ref()?;
    let picked = deny.choices.iter().position(|choice| match refusing {
        Some(at) => choice.index == at,
        None => choice.primary,
    })?;
    let mut choices: Vec<AnswerOffer> = deny
        .choices
        .iter()
        .map(|choice| {
            let not = (!choice.can_submit).then_some(Why::NothingWritten);
            AnswerOffer {
                press: of.does_unless(not, AskEvent::ConfirmDeny(choice.index)),
                ..of.refusal(choice.index)
            }
        })
        .collect();
    Some(NoteView {
        field: field.filter(|_| deny.takes_note),
        required: deny.note_required,
        send: choices.remove(picked),
        others: choices,
    })
}

fn switch(of: &Offers<'_>, state: &AskViewState, draft: &crate::AskDraft) -> Option<SwitchView> {
    let (with, on, turn) = if let Some(plan) = state.plan.as_ref().filter(|plan| plan.show_switch) {
        let on = draft.plan_auto_accept;
        (plan.switched?, on, AskEvent::SetPlanAutoAccept(!on))
    } else {
        let access = state
            .access
            .as_ref()
            .filter(|access| access.show_duration)?;
        let on = draft.grant_for_session;
        (access.session?, on, AskEvent::SetGrantForSession(!on))
    };
    Some(SwitchView {
        with: of.card.choices[with as usize].outcome.clone(),
        on,
        turn: of.does(turn),
    })
}

fn questions(
    of: &Offers<'_>,
    state: &AskViewState,
    entered: &Entered,
    way: Questions,
) -> Option<QuestionsView> {
    let (AskBody::Question(asked), Some(stands)) = (&of.card.body, &state.questions) else {
        return None;
    };
    // Somebody who went back to change one answer is done with the others.
    let advance = StepAdvance::NextUnanswered;
    let one_by_one = way == Questions::OneByOne;
    let given = |field| entered.fields.get(&field).map(crate::kit::Field::given);
    let held = asked
        .iter()
        .zip(&entered.draft.questions)
        .zip(&stands.steps);
    let each = (0..).zip(held).map(|(question, ((asked, item), step))| {
        let room = item.other.is_some() || !one_by_one;
        QuestionOffers {
            options: (0..asked.options.len() as u32)
                .map(|option| PickOffer {
                    picked: item.picked.contains(&option),
                    pick: of.does(AskEvent::ToggleOption {
                        question,
                        option,
                        auto_advance: one_by_one,
                        advance,
                    }),
                    look: of.does(AskEvent::HighlightOption {
                        question,
                        option: Some(option),
                    }),
                })
                .collect(),
            preview: step.preview_option,
            other: given(AskField::Other(question)).filter(|_| asked.allow_other && room),
            something_else: match (asked.allow_other && one_by_one, item.other.is_some()) {
                (false, _) => Offer::Hidden,
                (true, false) => of.does(AskEvent::OpenOther { question }),
                (true, true) => of.does(AskEvent::CloseOther { question }),
            },
            note: given(AskField::QuestionNote(question)).filter(|_| item.note_open),
            add_note: match item.note_open {
                false => of.does(AskEvent::OpenQuestionNote { question }),
                true => Offer::Hidden,
            },
            summary: step.summary.clone(),
            go: of.does(AskEvent::GoToStep(question)),
            next: of.does_unless(
                (!step.can_advance).then_some(Why::NothingAnswered),
                AskEvent::AdvanceQuestion {
                    question,
                    allow_empty_multi: false,
                    advance,
                },
            ),
            skip: of.does(AskEvent::SkipQuestion { question, advance }),
        }
    });
    let none = !stands.steps.iter().any(|step| step.decided);
    Some(QuestionsView {
        step: stands.step,
        reviewing: stands.reviewing,
        picking_answers: one_by_one && stands.tap_answers,
        each: each.collect(),
        send: of.does_unless(
            none.then_some(Why::NothingAnswered),
            AskEvent::SubmitQuestions,
        ),
        skip_all: match entered.answered_any() {
            false => of.does(AskEvent::SkipAllQuestions),
            true => Offer::Hidden,
        },
        review: match one_by_one {
            true => of.does(AskEvent::GoToReview),
            false => Offer::Hidden,
        },
    })
}

fn form(
    of: &Offers<'_>,
    fields: &[FormField],
    state: &AskViewState,
    entered: &Entered,
) -> Vec<FormFieldView> {
    let shown = state.form.as_ref().map(|form| &form.shown_problems);
    let problem_of = |at: u32| {
        let mut shown = shown.into_iter().flatten();
        Some(shown.find(|problem| problem.field == at)?.problem.clone())
    };
    let set = |field, value| of.does(AskEvent::SetFormValue { field, value });
    let offer = |picked, value, field| PickOffer {
        picked,
        pick: set(field, value),
        look: Offer::Hidden,
    };
    let held = fields.iter().zip(&entered.draft.form_values);
    let views = (0..).zip(held).filter_map(|(at, (field, value))| {
        let entry = match (&field.kind, value) {
            (_, FormValue::Text(_)) => {
                FormEntry::Text(entered.fields.get(&AskField::Form(at))?.given())
            }
            (_, FormValue::Toggle(on)) => FormEntry::Toggle {
                on: *on,
                turn: set(at, FormValue::Toggle(!on)),
            },
            (FormFieldKind::Choice { options }, FormValue::Choice(picked)) => FormEntry::OneOf {
                options: (0..options.len() as u32)
                    .map(|one| offer(*picked == Some(one), FormValue::Choice(Some(one)), at))
                    .collect(),
                none: set(at, FormValue::Choice(None)),
            },
            (FormFieldKind::Many { options, .. }, FormValue::Many(picked)) => FormEntry::AnyOf {
                options: (0..options.len() as u32)
                    .map(|one| {
                        let on = picked.contains(&one);
                        let mut then: Vec<u32> =
                            picked.iter().copied().filter(|held| *held != one).collect();
                        if !on {
                            then.push(one);
                            then.sort_unstable();
                        }
                        offer(on, FormValue::Many(then), at)
                    })
                    .collect(),
            },
            _ => return None,
        };
        Some(FormFieldView {
            entry,
            problem: problem_of(at),
        })
    });
    views.collect()
}
