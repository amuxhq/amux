//! Shared interactive state reducer for [`AskCard`].
//!
//! Every client (TUI, iOS, Mac, Android) drives an ask card through the same
//! state transitions: permission choice grouping, deny/send-back notes, plan
//! auto-accept toggle, access duration toggle, link-opened tracking,
//! multi-step questions with "Something else" and review, form validation, and
//! reply-instead. Renderers hold an [`AskDraft`], dispatch [`AskEvent`]s into
//! [`ask_reduce`], draw from the resulting [`AskViewState`], and submit the
//! returned [`AskSubmit`] when present.
//!
//! Zero English prose lives here: summaries and validation problems are typed
//! semantic values that each client localizes natively.

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ask::{
    AskBody, AskCard, ChoiceOutcome, QuestionResponse, answer_input, question_answer, reply_answer,
};
use crate::form::{FieldProblem, FormField, FormProblem, FormValue, form_answer, form_problems};

/// Minimal, round-trippable facts from an [`AskCard`] that the reducer needs.
///
/// Omits large patches, rendered markdown, inline runs, and Rust-only wire
/// [`crate::Answer`] payloads so mobile clients never serialize diffs across
/// the bridge on every keystroke.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct AskSpec {
    pub key: String,
    pub body: AskSpecBody,
    pub choices: Vec<ChoiceSpec>,
    pub reply_instead: bool,
    pub default_to_no: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ChoiceSpec {
    pub outcome: ChoiceOutcome,
    pub primary: bool,
    pub takes_note: bool,
    pub refuses: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AskSpecBody {
    Permission,
    Plan,
    Access,
    Link { local_page: bool },
    Question(Vec<QuestionSpec>),
    Form(Vec<FormField>),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct QuestionSpec {
    pub multi_select: bool,
    pub allow_other: bool,
    pub secret: bool,
    pub options: Vec<QuestionOptionSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct QuestionOptionSpec {
    pub label: String,
    pub has_preview: bool,
    pub recommended: bool,
}

impl AskCard {
    /// Extracts the lean [`AskSpec`] needed to initialize or reduce an
    /// [`AskDraft`] for this card.
    pub fn spec(&self) -> AskSpec {
        let body = match &self.body {
            AskBody::Command { .. } | AskBody::Edit { .. } | AskBody::Tool { .. } => {
                AskSpecBody::Permission
            }
            AskBody::Plan { .. } => AskSpecBody::Plan,
            AskBody::Access { .. } => AskSpecBody::Access,
            AskBody::Link { local_page, .. } => AskSpecBody::Link {
                local_page: *local_page,
            },
            AskBody::Question(questions) => AskSpecBody::Question(
                questions
                    .iter()
                    .map(|q| QuestionSpec {
                        multi_select: q.multi_select,
                        allow_other: q.allow_other,
                        secret: q.secret,
                        options: q
                            .options
                            .iter()
                            .map(|o| QuestionOptionSpec {
                                label: o.label.clone(),
                                has_preview: !o.preview.is_empty(),
                                recommended: o.recommended,
                            })
                            .collect(),
                    })
                    .collect(),
            ),
            AskBody::Form { fields, .. } => AskSpecBody::Form(fields.clone()),
            AskBody::Unknown => AskSpecBody::Unknown,
        };
        let choices = self
            .choices
            .iter()
            .map(|c| ChoiceSpec {
                outcome: c.outcome.clone(),
                primary: c.primary,
                takes_note: c.takes_note,
                refuses: c.refuses,
            })
            .collect();
        AskSpec {
            key: self.key.clone(),
            body,
            choices,
            reply_instead: self.reply_instead,
            default_to_no: self.default_to_no,
        }
    }
}

/// Which sub-mode the ask card is currently in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AskMode {
    #[default]
    Normal,
    /// Choosing a refusal / typing an optional or required note.
    DenyNote,
    /// Typing the person's own words instead of answering the ask.
    ReplyInstead,
}

/// Persistent interactive state for one open ask card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct AskDraft {
    pub ask_key: String,
    pub mode: AskMode,
    pub note: String,
    pub reply: String,
    pub plan_auto_accept: bool,
    pub grant_for_session: bool,
    pub link_opened: bool,
    pub step: u32,
    pub reviewing: bool,
    pub questions: Vec<QuestionDraftItem>,
    pub form_values: Vec<FormValue>,
    /// Sorted unique field indices edited by the user.
    pub form_touched: Vec<u32>,
    pub form_submit_attempted: bool,
}

/// Interactive state for one question inside a question ask.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct QuestionDraftItem {
    /// Sorted unique option indices currently picked.
    pub picked: Vec<u32>,
    /// `None` when "Something else" is closed; `Some(text)` while open.
    pub other: Option<String>,
    /// Option index last highlighted/tapped (selects which preview is shown).
    pub highlighted: Option<u32>,
    pub skipped: bool,
    /// Multi-select explicitly confirmed with nothing picked (TUI parity).
    pub confirmed_empty: bool,
    pub note: String,
    pub note_open: bool,
}

/// How advancing off a question picks the next step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum StepAdvance {
    /// Mobile style: go to `step + 1`, then Review after the last question.
    #[default]
    Sequential,
    /// TUI style: jump to the next undecided question circularly, else Review.
    NextUnanswered,
}

/// Every user interaction on an ask card across TUI, iOS, Mac, and Android.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AskEvent {
    /// Activate a choice by index. Opens `DenyNote` when the choice requires
    /// the deny/note step; otherwise emits [`AskSubmit::Choice`].
    Choose(u32),
    OpenDenyNote,
    CloseDenyNote,
    SetNote(String),
    /// Submit a refusal choice from the `DenyNote` step (enforcing required
    /// notes on `SendBack`).
    ConfirmDeny(u32),
    SetPlanAutoAccept(bool),
    ApprovePlan,
    SetGrantForSession(bool),
    GrantAccess,
    MarkLinkOpened,
    OpenReply,
    CloseReply,
    SetReply(String),
    SendReply,
    GoToStep(u32),
    GoToReview,
    /// Step back one level: Reply/DenyNote -> Normal, Review -> last question,
    /// step > 0 -> step - 1.
    StepBack,
    ToggleOption {
        question: u32,
        option: u32,
        auto_advance: bool,
        advance: StepAdvance,
    },
    HighlightOption {
        question: u32,
        option: Option<u32>,
    },
    OpenOther {
        question: u32,
    },
    CloseOther {
        question: u32,
    },
    SetOther {
        question: u32,
        text: String,
    },
    OpenQuestionNote {
        question: u32,
    },
    CloseQuestionNote {
        question: u32,
    },
    SetQuestionNote {
        question: u32,
        text: String,
    },
    SkipQuestion {
        question: u32,
        advance: StepAdvance,
    },
    SkipAllQuestions,
    AdvanceQuestion {
        question: u32,
        allow_empty_multi: bool,
        advance: StepAdvance,
    },
    SubmitQuestions,
    SetFormValue {
        field: u32,
        value: FormValue,
    },
    SubmitForm,
}

/// Pure submission intent produced by [`ask_reduce`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AskSubmit {
    Choice {
        choice: u32,
        note: String,
    },
    Questions {
        responses: Vec<QuestionResponse>,
    },
    Reply {
        text: String,
        so_far: Vec<QuestionResponse>,
    },
    Form {
        values: Vec<FormValue>,
    },
}

/// Derived UI state so clients never re-derive choice partitioning, button
/// enablement, preview selection, step status, or form validation rules.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct AskViewState {
    pub mode: AskMode,
    pub can_send_reply: bool,
    pub permission: Option<PermissionControls>,
    pub plan: Option<PlanControls>,
    pub access: Option<AccessControls>,
    pub link: Option<LinkControls>,
    pub deny_note: Option<DenyNoteView>,
    pub questions: Option<QuestionsViewState>,
    pub form: Option<FormViewState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct PermissionControls {
    pub primary: Option<u32>,
    pub scopes: Vec<u32>,
    pub denies: Vec<u32>,
    pub deny_opens_step: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct PlanControls {
    pub plain: Option<u32>,
    pub switched: Option<u32>,
    pub active_approve: Option<u32>,
    pub denies: Vec<u32>,
    pub show_switch: bool,
    pub note_required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct AccessControls {
    pub turn: Option<u32>,
    pub session: Option<u32>,
    pub active_grant: Option<u32>,
    pub denies: Vec<u32>,
    pub show_duration: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct LinkControls {
    pub show_open: bool,
    pub done: Option<u32>,
    pub declines: Vec<u32>,
    pub opened: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct DenyNoteView {
    pub choices: Vec<DenyNoteChoice>,
    pub takes_note: bool,
    pub note_required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct DenyNoteChoice {
    pub index: u32,
    pub primary: bool,
    pub takes_note: bool,
    pub note_required: bool,
    pub can_submit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct QuestionsViewState {
    pub step: u32,
    pub reviewing: bool,
    pub show_steps: bool,
    pub tap_answers: bool,
    pub steps: Vec<QuestionStepState>,
    pub can_send_all: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct QuestionStepState {
    pub answered: bool,
    pub decided: bool,
    pub can_advance: bool,
    pub preview_option: Option<u32>,
    pub summary: QuestionAnswerSummary,
}

/// Structured review-step summary for one question (zero English strings).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum QuestionAnswerSummary {
    Unanswered,
    Skipped,
    SecretAnswered,
    Answered {
        labels: Vec<String>,
        other: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct FormViewState {
    /// Every current validation problem across all fields.
    pub problems: Vec<FormProblem>,
    /// Inline problems currently surfaced (touched fields, changed fields with
    /// non-required errors, or all problems once submission was attempted).
    pub shown_problems: Vec<FormProblem>,
    pub can_submit: bool,
    pub submit_choice: Option<u32>,
    pub decline_choice: Option<u32>,
}

/// Result of initializing or reducing an ask card.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct AskTransition {
    pub draft: AskDraft,
    pub view: AskViewState,
    pub submit: Option<AskSubmit>,
}

/// Initializes an [`AskDraft`] for `spec`, restoring `kept` if it matches
/// `spec.key` and normalizing question/form shapes.
///
/// When `preselect_recommended` is true and no matching `kept` draft is
/// restored, each question starts with its first recommended option picked
/// (Mac's default); clearing those picks later is preserved in `kept` so
/// revisiting the card does not re-pick them.
pub fn ask_draft_init(
    spec: &AskSpec,
    kept: Option<AskDraft>,
    preselect_recommended: bool,
) -> AskTransition {
    let mut draft = match kept {
        Some(existing) if existing.ask_key == spec.key => existing,
        _ => {
            let mut fresh = AskDraft {
                ask_key: spec.key.clone(),
                ..AskDraft::default()
            };
            normalize_draft(spec, &mut fresh);
            if preselect_recommended && let AskSpecBody::Question(questions) = &spec.body {
                for (q, item) in questions.iter().zip(fresh.questions.iter_mut()) {
                    if let Some(rec) = q.options.iter().position(|o| o.recommended) {
                        item.picked = vec![rec as u32];
                    }
                }
            }
            fresh
        }
    };
    normalize_draft(spec, &mut draft);
    let view = ask_view_state(spec, &draft);
    AskTransition {
        draft,
        view,
        submit: None,
    }
}

/// Applies `event` to `draft` under `spec`, returning the updated draft,
/// derived [`AskViewState`], and optional [`AskSubmit`].
pub fn ask_reduce(spec: &AskSpec, draft: &AskDraft, event: AskEvent) -> AskTransition {
    let mut next = if draft.ask_key == spec.key {
        draft.clone()
    } else {
        AskDraft {
            ask_key: spec.key.clone(),
            ..AskDraft::default()
        }
    };
    normalize_draft(spec, &mut next);
    let mut submit = None;

    match event {
        AskEvent::Choose(index) => {
            if let Some(choice) = spec.choices.get(index as usize) {
                let multi_deny_step =
                    matches!(spec.body, AskSpecBody::Permission | AskSpecBody::Plan)
                        && deny_opens_step(spec);
                if (choice.refuses && multi_deny_step) || choice.takes_note {
                    next.mode = AskMode::DenyNote;
                } else {
                    submit = Some(AskSubmit::Choice {
                        choice: index,
                        note: String::new(),
                    });
                }
            }
        }
        AskEvent::OpenDenyNote => {
            if deny_note_view(spec, &next).is_some() {
                next.mode = AskMode::DenyNote;
            }
        }
        AskEvent::CloseDenyNote => {
            if next.mode == AskMode::DenyNote {
                next.mode = AskMode::Normal;
            }
        }
        AskEvent::SetNote(note) => {
            next.note = note;
        }
        AskEvent::ConfirmDeny(index) => {
            if let Some(choice) = spec.choices.get(index as usize) {
                let trimmed = next.note.trim();
                let required = choice_note_required(choice);
                if !required || !trimmed.is_empty() {
                    submit = Some(AskSubmit::Choice {
                        choice: index,
                        note: if choice.takes_note {
                            trimmed.to_owned()
                        } else {
                            String::new()
                        },
                    });
                }
            }
        }
        AskEvent::SetPlanAutoAccept(auto_accept) => {
            next.plan_auto_accept = auto_accept;
        }
        AskEvent::ApprovePlan => {
            if let Some(controls) = plan_controls(spec, &next)
                && let Some(choice) = controls.active_approve
            {
                submit = Some(AskSubmit::Choice {
                    choice,
                    note: String::new(),
                });
            }
        }
        AskEvent::SetGrantForSession(for_session) => {
            next.grant_for_session = for_session;
        }
        AskEvent::GrantAccess => {
            if let Some(controls) = access_controls(spec, &next)
                && let Some(choice) = controls.active_grant
            {
                submit = Some(AskSubmit::Choice {
                    choice,
                    note: String::new(),
                });
            }
        }
        AskEvent::MarkLinkOpened => {
            next.link_opened = true;
        }
        AskEvent::OpenReply => {
            if spec.reply_instead || matches!(spec.body, AskSpecBody::Question(_)) {
                next.mode = AskMode::ReplyInstead;
            }
        }
        AskEvent::CloseReply => {
            if next.mode == AskMode::ReplyInstead {
                next.mode = AskMode::Normal;
            }
        }
        AskEvent::SetReply(reply) => {
            next.reply = reply;
        }
        AskEvent::SendReply => {
            let trimmed = next.reply.trim();
            if !trimmed.is_empty() {
                submit = Some(AskSubmit::Reply {
                    text: trimmed.to_owned(),
                    so_far: ask_question_responses(spec, &next),
                });
            }
        }
        AskEvent::GoToStep(step) => {
            if let AskSpecBody::Question(questions) = &spec.body
                && !questions.is_empty()
            {
                next.step = step.min((questions.len() - 1) as u32);
                next.reviewing = false;
                next.mode = AskMode::Normal;
            }
        }
        AskEvent::GoToReview => {
            if let AskSpecBody::Question(questions) = &spec.body
                && questions.len() > 1
            {
                next.reviewing = true;
                next.mode = AskMode::Normal;
            }
        }
        AskEvent::StepBack => {
            if next.mode != AskMode::Normal {
                next.mode = AskMode::Normal;
            } else if next.reviewing {
                next.reviewing = false;
                if let AskSpecBody::Question(questions) = &spec.body
                    && !questions.is_empty()
                {
                    next.step = (questions.len() - 1) as u32;
                }
            } else if next.step > 0 {
                next.step -= 1;
            }
        }
        AskEvent::ToggleOption {
            question,
            option,
            auto_advance,
            advance,
        } => {
            if let AskSpecBody::Question(questions) = &spec.body
                && let Some(q) = questions.get(question as usize)
                && (option as usize) < q.options.len()
            {
                let item = &mut next.questions[question as usize];
                item.skipped = false;
                item.confirmed_empty = false;
                item.highlighted = Some(option);
                if q.multi_select {
                    if let Ok(pos) = item.picked.binary_search(&option) {
                        item.picked.remove(pos);
                    } else {
                        item.picked.push(option);
                        item.picked.sort_unstable();
                    }
                } else {
                    item.picked.clear();
                    item.picked.push(option);
                    item.other = None;
                    let has_previews = q.options.iter().any(|o| o.has_preview);
                    let note_open = item.note_open;
                    if auto_advance && !has_previews && !note_open {
                        if questions.len() == 1 {
                            submit = Some(AskSubmit::Questions {
                                responses: ask_question_responses(spec, &next),
                            });
                        } else {
                            advance_question_step(questions, &mut next, question, advance);
                        }
                    }
                }
            }
        }
        AskEvent::HighlightOption { question, option } => {
            if let AskSpecBody::Question(questions) = &spec.body
                && let Some(q) = questions.get(question as usize)
            {
                next.questions[question as usize].highlighted =
                    option.filter(|&idx| (idx as usize) < q.options.len());
            }
        }
        AskEvent::OpenOther { question } => {
            if let AskSpecBody::Question(questions) = &spec.body
                && let Some(q) = questions.get(question as usize)
                && q.allow_other
            {
                let item = &mut next.questions[question as usize];
                item.skipped = false;
                item.confirmed_empty = false;
                if !q.multi_select {
                    item.picked.clear();
                }
                if item.other.is_none() {
                    item.other = Some(String::new());
                }
            }
        }
        AskEvent::CloseOther { question } => {
            if let Some(item) = next.questions.get_mut(question as usize) {
                item.other = None;
            }
        }
        AskEvent::SetOther { question, text } => {
            if let AskSpecBody::Question(questions) = &spec.body
                && let Some(q) = questions.get(question as usize)
                && q.allow_other
            {
                let item = &mut next.questions[question as usize];
                item.skipped = false;
                item.confirmed_empty = false;
                if !q.multi_select && !text.is_empty() {
                    item.picked.clear();
                }
                item.other = Some(text);
            }
        }
        AskEvent::OpenQuestionNote { question } => {
            if let Some(item) = next.questions.get_mut(question as usize) {
                item.note_open = true;
            }
        }
        AskEvent::CloseQuestionNote { question } => {
            if let Some(item) = next.questions.get_mut(question as usize) {
                item.note_open = false;
            }
        }
        AskEvent::SetQuestionNote { question, text } => {
            if let Some(item) = next.questions.get_mut(question as usize) {
                item.note = text;
            }
        }
        AskEvent::SkipQuestion { question, advance } => {
            if let AskSpecBody::Question(questions) = &spec.body
                && (question as usize) < questions.len()
            {
                let item = &mut next.questions[question as usize];
                item.picked.clear();
                item.other = None;
                item.confirmed_empty = false;
                item.skipped = true;
                if questions.len() == 1 {
                    submit = Some(AskSubmit::Questions {
                        responses: ask_question_responses(spec, &next),
                    });
                } else {
                    advance_question_step(questions, &mut next, question, advance);
                }
            }
        }
        AskEvent::SkipAllQuestions => {
            if let AskSpecBody::Question(questions) = &spec.body
                && !questions.is_empty()
            {
                for item in &mut next.questions {
                    item.picked.clear();
                    item.other = None;
                    item.confirmed_empty = false;
                    item.skipped = true;
                }
                submit = Some(AskSubmit::Questions {
                    responses: ask_question_responses(spec, &next),
                });
            }
        }
        AskEvent::AdvanceQuestion {
            question,
            allow_empty_multi,
            advance,
        } => {
            if let AskSpecBody::Question(questions) = &spec.body
                && let Some(q) = questions.get(question as usize)
            {
                let item = &mut next.questions[question as usize];
                if !question_answered(q, item) && allow_empty_multi && q.multi_select {
                    item.confirmed_empty = true;
                    item.skipped = false;
                }
                if question_answered(q, item) {
                    if questions.len() == 1 {
                        submit = Some(AskSubmit::Questions {
                            responses: ask_question_responses(spec, &next),
                        });
                    } else {
                        advance_question_step(questions, &mut next, question, advance);
                    }
                }
            }
        }
        AskEvent::SubmitQuestions => {
            if let AskSpecBody::Question(questions) = &spec.body
                && !questions.is_empty()
                && questions
                    .iter()
                    .zip(&next.questions)
                    .any(|(q, item)| question_decided(q, item))
            {
                submit = Some(AskSubmit::Questions {
                    responses: ask_question_responses(spec, &next),
                });
            }
        }
        AskEvent::SetFormValue { field, value } => {
            if let AskSpecBody::Form(fields) = &spec.body
                && (field as usize) < fields.len()
            {
                next.form_values[field as usize] = value;
                if let Err(pos) = next.form_touched.binary_search(&field) {
                    next.form_touched.insert(pos, field);
                }
            }
        }
        AskEvent::SubmitForm => {
            if let AskSpecBody::Form(fields) = &spec.body {
                next.form_submit_attempted = true;
                if form_problems(fields, &next.form_values).is_empty() {
                    submit = Some(AskSubmit::Form {
                        values: next.form_values.clone(),
                    });
                }
            }
        }
    }

    let view = ask_view_state(spec, &next);
    AskTransition {
        draft: next,
        view,
        submit,
    }
}

/// Computes the derived [`AskViewState`] for `spec` and `draft`.
pub fn ask_view_state(spec: &AskSpec, draft: &AskDraft) -> AskViewState {
    let mut normalized = if draft.ask_key == spec.key {
        draft.clone()
    } else {
        AskDraft {
            ask_key: spec.key.clone(),
            ..AskDraft::default()
        }
    };
    normalize_draft(spec, &mut normalized);

    let permission = matches!(spec.body, AskSpecBody::Permission).then(|| {
        let primary = spec
            .choices
            .iter()
            .position(|c| c.primary && !c.refuses)
            .or_else(|| spec.choices.iter().position(|c| !c.refuses))
            .map(|i| i as u32);
        let scopes = spec
            .choices
            .iter()
            .enumerate()
            .filter(|(i, c)| !c.refuses && Some(*i as u32) != primary)
            .map(|(i, _)| i as u32)
            .collect();
        let denies: Vec<u32> = spec
            .choices
            .iter()
            .enumerate()
            .filter(|(_, c)| c.refuses)
            .map(|(i, _)| i as u32)
            .collect();
        PermissionControls {
            primary,
            scopes,
            denies,
            deny_opens_step: deny_opens_step(spec),
        }
    });

    let plan = plan_controls(spec, &normalized);
    let access = access_controls(spec, &normalized);
    let link = match spec.body {
        AskSpecBody::Link { local_page } => {
            let done = spec
                .choices
                .iter()
                .position(|c| matches!(c.outcome, ChoiceOutcome::OpenLink))
                .or_else(|| spec.choices.iter().position(|c| !c.refuses))
                .map(|i| i as u32);
            let declines = spec
                .choices
                .iter()
                .enumerate()
                .filter(|(_, c)| c.refuses)
                .map(|(i, _)| i as u32)
                .collect();
            Some(LinkControls {
                show_open: !local_page,
                done,
                declines,
                opened: normalized.link_opened,
            })
        }
        _ => None,
    };

    let deny_note = deny_note_view(spec, &normalized);
    let questions = match &spec.body {
        AskSpecBody::Question(qs) => Some(questions_view_state(qs, &normalized)),
        _ => None,
    };
    let form = match &spec.body {
        AskSpecBody::Form(fields) => Some(form_view_state(spec, fields, &normalized)),
        _ => None,
    };

    AskViewState {
        mode: normalized.mode,
        can_send_reply: !normalized.reply.trim().is_empty(),
        permission,
        plan,
        access,
        link,
        deny_note,
        questions,
        form,
    }
}

/// Builds the ordered [`QuestionResponse`] vector from `draft` for a question
/// ask (empty for non-question asks).
pub fn ask_question_responses(spec: &AskSpec, draft: &AskDraft) -> Vec<QuestionResponse> {
    let AskSpecBody::Question(questions) = &spec.body else {
        return Vec::new();
    };
    questions
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let Some(item) = draft.questions.get(i) else {
                return QuestionResponse::skip();
            };
            if item.skipped && !question_answered(q, item) {
                return QuestionResponse {
                    picked: Vec::new(),
                    other: None,
                    note: item.note.trim().to_owned(),
                };
            }
            let other = item
                .other
                .as_deref()
                .filter(|t| !t.trim().is_empty())
                .map(str::to_owned);
            QuestionResponse {
                picked: item.picked.clone(),
                other,
                note: item.note.trim().to_owned(),
            }
        })
        .collect()
}

/// Converts an [`AskSubmit`] directly into the wire [`wire::Input`] for `card`.
///
/// Used by TUI and `app-runtime` so submission assembly is never duplicated.
pub fn ask_submit_input(card: &AskCard, submit: &AskSubmit) -> Option<wire::Input> {
    match submit {
        AskSubmit::Choice { choice, note } => {
            let choice = card.choices.get(*choice as usize)?;
            answer_input(card, &choice.answer, note)
        }
        AskSubmit::Questions { responses } => {
            let answer = question_answer(card, responses);
            answer_input(card, &answer, "")
        }
        AskSubmit::Reply { text, so_far } => {
            let answer = reply_answer(card, text, so_far);
            answer_input(card, &answer, "")
        }
        AskSubmit::Form { values } => {
            let answer = form_answer(card, values).ok()??;
            answer_input(card, &answer, "")
        }
    }
}

fn normalize_draft(spec: &AskSpec, draft: &mut AskDraft) {
    draft.ask_key = spec.key.clone();
    match &spec.body {
        AskSpecBody::Question(questions) => {
            if draft.questions.len() != questions.len() {
                draft
                    .questions
                    .resize_with(questions.len(), QuestionDraftItem::default);
            }
            for (q, item) in questions.iter().zip(&mut draft.questions) {
                let n = q.options.len() as u32;
                item.picked.retain(|&idx| idx < n);
                item.picked.sort_unstable();
                item.picked.dedup();
                if !q.multi_select && item.picked.len() > 1 {
                    item.picked.truncate(1);
                }
                if !q.allow_other {
                    item.other = None;
                }
                item.highlighted = item.highlighted.filter(|&idx| idx < n);
            }
            if questions.is_empty() {
                draft.step = 0;
                draft.reviewing = false;
            } else {
                draft.step = draft.step.min((questions.len() - 1) as u32);
                if questions.len() <= 1 {
                    draft.reviewing = false;
                }
            }
        }
        AskSpecBody::Form(fields) => {
            if draft.form_values.len() != fields.len() {
                draft.form_values = fields.iter().map(|f| f.initial.clone()).collect();
                draft.form_touched.clear();
                draft.form_submit_attempted = false;
            }
            let n = fields.len() as u32;
            draft.form_touched.retain(|&idx| idx < n);
            draft.form_touched.sort_unstable();
            draft.form_touched.dedup();
        }
        _ => {}
    }
}

fn deny_opens_step(spec: &AskSpec) -> bool {
    let denies: Vec<&ChoiceSpec> = spec.choices.iter().filter(|c| c.refuses).collect();
    denies.len() > 1 || denies.first().is_some_and(|c| c.takes_note)
}

fn choice_note_required(choice: &ChoiceSpec) -> bool {
    matches!(choice.outcome, ChoiceOutcome::SendBack)
}

fn deny_note_view(spec: &AskSpec, draft: &AskDraft) -> Option<DenyNoteView> {
    let denies: Vec<(u32, &ChoiceSpec)> = spec
        .choices
        .iter()
        .enumerate()
        .filter(|(_, c)| c.refuses)
        .map(|(i, c)| (i as u32, c))
        .collect();
    if denies.is_empty() {
        return None;
    }
    // Order DenyAndStop first (secondary outline), then Deny / SendBack /
    // other refusals (primary action), matching iOS and Android layouts.
    let mut ordered: Vec<(u32, &ChoiceSpec)> = Vec::with_capacity(denies.len());
    for &(i, c) in &denies {
        if matches!(c.outcome, ChoiceOutcome::DenyAndStop) {
            ordered.push((i, c));
        }
    }
    for &(i, c) in &denies {
        if !matches!(c.outcome, ChoiceOutcome::DenyAndStop) {
            ordered.push((i, c));
        }
    }
    let has_note = !draft.note.trim().is_empty();
    let takes_note = ordered.iter().any(|(_, c)| c.takes_note);
    let note_required = ordered.iter().all(|(_, c)| choice_note_required(c));
    let last_index = ordered.len().saturating_sub(1);
    let choices = ordered
        .iter()
        .enumerate()
        .map(|(pos, &(index, choice))| {
            let required = choice_note_required(choice);
            DenyNoteChoice {
                index,
                primary: pos == last_index,
                takes_note: choice.takes_note,
                note_required: required,
                can_submit: !required || has_note,
            }
        })
        .collect();
    Some(DenyNoteView {
        choices,
        takes_note,
        note_required,
    })
}

fn plan_controls(spec: &AskSpec, draft: &AskDraft) -> Option<PlanControls> {
    if !matches!(spec.body, AskSpecBody::Plan) {
        return None;
    }
    let plain = spec
        .choices
        .iter()
        .position(
            |c| matches!(&c.outcome, ChoiceOutcome::ApprovePlan { mode, .. } if mode.is_empty()),
        )
        .map(|i| i as u32);
    let switched = spec
        .choices
        .iter()
        .position(
            |c| matches!(&c.outcome, ChoiceOutcome::ApprovePlan { mode, .. } if !mode.is_empty()),
        )
        .map(|i| i as u32);
    let show_switch = plain.is_some() && switched.is_some();
    let active_approve = if show_switch && draft.plan_auto_accept {
        switched
    } else {
        plain.or(switched)
    };
    let denies: Vec<u32> = spec
        .choices
        .iter()
        .enumerate()
        .filter(|(_, c)| c.refuses)
        .map(|(i, _)| i as u32)
        .collect();
    let note_required = !denies.is_empty()
        && denies
            .iter()
            .all(|&i| choice_note_required(&spec.choices[i as usize]));
    Some(PlanControls {
        plain,
        switched,
        active_approve,
        denies,
        show_switch,
        note_required,
    })
}

fn access_controls(spec: &AskSpec, draft: &AskDraft) -> Option<AccessControls> {
    if !matches!(spec.body, AskSpecBody::Access) {
        return None;
    }
    let turn = spec
        .choices
        .iter()
        .position(|c| matches!(c.outcome, ChoiceOutcome::GrantForTurn))
        .map(|i| i as u32);
    let session = spec
        .choices
        .iter()
        .position(|c| matches!(c.outcome, ChoiceOutcome::GrantForSession))
        .map(|i| i as u32);
    let show_duration = turn.is_some() && session.is_some();
    let active_grant = if show_duration && draft.grant_for_session {
        session
    } else {
        turn.or(session)
    };
    let denies = spec
        .choices
        .iter()
        .enumerate()
        .filter(|(_, c)| c.refuses)
        .map(|(i, _)| i as u32)
        .collect();
    Some(AccessControls {
        turn,
        session,
        active_grant,
        denies,
        show_duration,
    })
}

fn question_answered(question: &QuestionSpec, item: &QuestionDraftItem) -> bool {
    !item.picked.is_empty()
        || item
            .other
            .as_deref()
            .is_some_and(|text| !text.trim().is_empty())
        || (question.multi_select && item.confirmed_empty)
}

fn question_decided(question: &QuestionSpec, item: &QuestionDraftItem) -> bool {
    question_answered(question, item) || item.skipped
}

fn advance_question_step(
    questions: &[QuestionSpec],
    draft: &mut AskDraft,
    current: u32,
    advance: StepAdvance,
) {
    let count = questions.len();
    if count <= 1 {
        draft.step = 0;
        draft.reviewing = false;
        return;
    }
    match advance {
        StepAdvance::Sequential => {
            if (current as usize) + 1 < count {
                draft.step = current + 1;
                draft.reviewing = false;
            } else {
                draft.reviewing = true;
            }
        }
        StepAdvance::NextUnanswered => {
            for ahead in 1..count {
                let candidate = ((current as usize) + ahead) % count;
                if !question_decided(&questions[candidate], &draft.questions[candidate]) {
                    draft.step = candidate as u32;
                    draft.reviewing = false;
                    return;
                }
            }
            draft.reviewing = true;
        }
    }
}

fn questions_view_state(questions: &[QuestionSpec], draft: &AskDraft) -> QuestionsViewState {
    let steps: Vec<QuestionStepState> = questions
        .iter()
        .zip(&draft.questions)
        .map(|(q, item)| {
            let answered = question_answered(q, item);
            let decided = answered || item.skipped;
            let preview_option =
                item.highlighted
                    .filter(|&idx| q.options.get(idx as usize).is_some_and(|o| o.has_preview))
                    .or_else(|| {
                        item.picked.first().copied().filter(|&idx| {
                            q.options.get(idx as usize).is_some_and(|o| o.has_preview)
                        })
                    })
                    .or_else(|| {
                        q.options
                            .iter()
                            .position(|o| o.has_preview)
                            .map(|i| i as u32)
                    });
            let summary = if !decided {
                QuestionAnswerSummary::Unanswered
            } else if item.skipped && !answered {
                QuestionAnswerSummary::Skipped
            } else if q.secret {
                QuestionAnswerSummary::SecretAnswered
            } else {
                let labels = item
                    .picked
                    .iter()
                    .filter_map(|&idx| q.options.get(idx as usize).map(|o| o.label.clone()))
                    .collect();
                let other = item
                    .other
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned);
                QuestionAnswerSummary::Answered { labels, other }
            };
            QuestionStepState {
                answered,
                decided,
                can_advance: answered,
                preview_option,
                summary,
            }
        })
        .collect();

    let tap_answers = questions.len() == 1
        && !questions[0].multi_select
        && !questions[0].options.iter().any(|o| o.has_preview)
        && !draft.questions[0].note_open;
    let can_send_all = !steps.is_empty() && steps.iter().all(|s| s.decided);

    QuestionsViewState {
        step: draft.step,
        reviewing: draft.reviewing,
        show_steps: questions.len() > 1,
        tap_answers,
        steps,
        can_send_all,
    }
}

fn form_view_state(spec: &AskSpec, fields: &[FormField], draft: &AskDraft) -> FormViewState {
    let problems = form_problems(fields, &draft.form_values);
    let shown_problems = problems
        .iter()
        .filter(|problem| {
            if draft.form_submit_attempted {
                return true;
            }
            let touched = draft.form_touched.binary_search(&problem.field).is_ok();
            if touched {
                return true;
            }
            let changed = fields
                .get(problem.field as usize)
                .zip(draft.form_values.get(problem.field as usize))
                .is_some_and(|(field, value)| value != &field.initial);
            changed && problem.problem != FieldProblem::Required
        })
        .cloned()
        .collect();
    let submit_choice = spec
        .choices
        .iter()
        .position(|c| matches!(c.outcome, ChoiceOutcome::Submit))
        .or_else(|| spec.choices.iter().position(|c| !c.refuses))
        .map(|i| i as u32);
    let decline_choice = spec
        .choices
        .iter()
        .position(|c| matches!(c.outcome, ChoiceOutcome::Decline))
        .or_else(|| spec.choices.iter().position(|c| c.refuses))
        .map(|i| i as u32);
    FormViewState {
        can_submit: problems.is_empty(),
        problems,
        shown_problems,
        submit_choice,
        decline_choice,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form::FormFieldKind;

    fn choice(outcome: ChoiceOutcome, primary: bool, takes_note: bool) -> ChoiceSpec {
        ChoiceSpec {
            refuses: outcome.refuses(),
            outcome,
            primary,
            takes_note,
        }
    }

    #[test]
    fn permission_deny_with_note_opens_step_and_orders_stop_first() {
        let spec = AskSpec {
            key: "ask-1".into(),
            body: AskSpecBody::Permission,
            choices: vec![
                choice(ChoiceOutcome::AllowOnce, true, false),
                choice(ChoiceOutcome::AllowForSession, false, false),
                choice(ChoiceOutcome::Deny, false, true),
                choice(ChoiceOutcome::DenyAndStop, false, true),
            ],
            reply_instead: false,
            default_to_no: false,
        };
        let t0 = ask_draft_init(&spec, None, false);
        let perm = t0.view.permission.as_ref().unwrap();
        assert_eq!(perm.primary, Some(0));
        assert_eq!(perm.scopes, vec![1]);
        assert_eq!(perm.denies, vec![2, 3]);
        assert!(perm.deny_opens_step);

        // Choosing Deny opens DenyNote instead of submitting immediately.
        let t1 = ask_reduce(&spec, &t0.draft, AskEvent::Choose(2));
        assert_eq!(t1.view.mode, AskMode::DenyNote);
        assert!(t1.submit.is_none());
        let deny = t1.view.deny_note.as_ref().unwrap();
        assert_eq!(deny.choices[0].index, 3); // DenyAndStop first
        assert!(!deny.choices[0].primary);
        assert_eq!(deny.choices[1].index, 2); // Deny second (primary)
        assert!(deny.choices[1].primary);
        assert!(deny.choices[1].can_submit); // note optional on Deny

        let t2 = ask_reduce(&spec, &t1.draft, AskEvent::SetNote("  use cargo  ".into()));
        let t3 = ask_reduce(&spec, &t2.draft, AskEvent::ConfirmDeny(2));
        assert_eq!(
            t3.submit,
            Some(AskSubmit::Choice {
                choice: 2,
                note: "use cargo".into(),
            })
        );
    }

    #[test]
    fn plan_send_back_requires_non_blank_note_and_auto_accept_switches_choice() {
        let spec = AskSpec {
            key: "plan-1".into(),
            body: AskSpecBody::Plan,
            choices: vec![
                choice(
                    ChoiceOutcome::ApprovePlan {
                        mode: String::new(),
                        mode_name: String::new(),
                    },
                    true,
                    false,
                ),
                choice(
                    ChoiceOutcome::ApprovePlan {
                        mode: "acceptEdits".into(),
                        mode_name: "Accept edits".into(),
                    },
                    false,
                    false,
                ),
                choice(ChoiceOutcome::SendBack, false, true),
            ],
            reply_instead: false,
            default_to_no: false,
        };
        let t0 = ask_draft_init(&spec, None, false);
        let plan = t0.view.plan.as_ref().unwrap();
        assert!(plan.show_switch);
        assert_eq!(plan.active_approve, Some(0));
        assert!(plan.note_required);

        let t1 = ask_reduce(&spec, &t0.draft, AskEvent::SetPlanAutoAccept(true));
        assert_eq!(t1.view.plan.as_ref().unwrap().active_approve, Some(1));
        let t2 = ask_reduce(&spec, &t1.draft, AskEvent::ApprovePlan);
        assert_eq!(
            t2.submit,
            Some(AskSubmit::Choice {
                choice: 1,
                note: String::new(),
            })
        );

        // SendBack refuses blank note.
        let t3 = ask_reduce(&spec, &t0.draft, AskEvent::Choose(2));
        assert_eq!(t3.view.mode, AskMode::DenyNote);
        assert!(!t3.view.deny_note.as_ref().unwrap().choices[0].can_submit);
        let t4 = ask_reduce(&spec, &t3.draft, AskEvent::ConfirmDeny(2));
        assert!(t4.submit.is_none());
        let t5 = ask_reduce(&spec, &t3.draft, AskEvent::SetNote("split step 2".into()));
        let t6 = ask_reduce(&spec, &t5.draft, AskEvent::ConfirmDeny(2));
        assert_eq!(
            t6.submit,
            Some(AskSubmit::Choice {
                choice: 2,
                note: "split step 2".into(),
            })
        );
    }

    #[test]
    fn single_question_without_previews_submits_on_tap_and_with_preview_waits() {
        let opt = |label: &str, has_preview: bool| QuestionOptionSpec {
            label: label.into(),
            has_preview,
            recommended: false,
        };
        let simple = AskSpec {
            key: "q1".into(),
            body: AskSpecBody::Question(vec![QuestionSpec {
                multi_select: false,
                allow_other: true,
                secret: false,
                options: vec![opt("A", false), opt("B", false)],
            }]),
            choices: Vec::new(),
            reply_instead: true,
            default_to_no: false,
        };
        let t0 = ask_draft_init(&simple, None, false);
        assert!(t0.view.questions.as_ref().unwrap().tap_answers);
        let t1 = ask_reduce(
            &simple,
            &t0.draft,
            AskEvent::ToggleOption {
                question: 0,
                option: 1,
                auto_advance: true,
                advance: StepAdvance::Sequential,
            },
        );
        assert_eq!(
            t1.submit,
            Some(AskSubmit::Questions {
                responses: vec![QuestionResponse {
                    picked: vec![1],
                    other: None,
                    note: String::new(),
                }],
            })
        );

        // With preview, tap highlights & picks without submitting immediately.
        let with_preview = AskSpec {
            key: "q2".into(),
            body: AskSpecBody::Question(vec![QuestionSpec {
                multi_select: false,
                allow_other: false,
                secret: false,
                options: vec![opt("A", true), opt("B", false)],
            }]),
            choices: Vec::new(),
            reply_instead: false,
            default_to_no: false,
        };
        let p0 = ask_draft_init(&with_preview, None, false);
        assert!(!p0.view.questions.as_ref().unwrap().tap_answers);
        let p1 = ask_reduce(
            &with_preview,
            &p0.draft,
            AskEvent::ToggleOption {
                question: 0,
                option: 0,
                auto_advance: true,
                advance: StepAdvance::Sequential,
            },
        );
        assert!(p1.submit.is_none());
        assert_eq!(
            p1.view.questions.as_ref().unwrap().steps[0].preview_option,
            Some(0)
        );
        let p2 = ask_reduce(
            &with_preview,
            &p1.draft,
            AskEvent::AdvanceQuestion {
                question: 0,
                allow_empty_multi: false,
                advance: StepAdvance::Sequential,
            },
        );
        assert!(matches!(p2.submit, Some(AskSubmit::Questions { .. })));
    }

    #[test]
    fn multi_question_flow_other_secret_review_and_step_back() {
        let opt = |label: &str| QuestionOptionSpec {
            label: label.into(),
            has_preview: false,
            recommended: false,
        };
        let spec = AskSpec {
            key: "mq".into(),
            body: AskSpecBody::Question(vec![
                QuestionSpec {
                    multi_select: false,
                    allow_other: true,
                    secret: true,
                    options: vec![opt("One")],
                },
                QuestionSpec {
                    multi_select: true,
                    allow_other: true,
                    secret: false,
                    options: vec![opt("Alpha"), opt("Beta")],
                },
            ]),
            choices: Vec::new(),
            reply_instead: true,
            default_to_no: false,
        };
        let t0 = ask_draft_init(&spec, None, false);
        let t1 = ask_reduce(&spec, &t0.draft, AskEvent::OpenOther { question: 0 });
        let t2 = ask_reduce(
            &spec,
            &t1.draft,
            AskEvent::SetOther {
                question: 0,
                text: "s3cr3t".into(),
            },
        );
        let t3 = ask_reduce(
            &spec,
            &t2.draft,
            AskEvent::AdvanceQuestion {
                question: 0,
                allow_empty_multi: false,
                advance: StepAdvance::Sequential,
            },
        );
        assert_eq!(t3.draft.step, 1);
        assert!(!t3.draft.reviewing);
        assert_eq!(
            t3.view.questions.as_ref().unwrap().steps[0].summary,
            QuestionAnswerSummary::SecretAnswered
        );

        let t4 = ask_reduce(
            &spec,
            &t3.draft,
            AskEvent::SkipQuestion {
                question: 1,
                advance: StepAdvance::Sequential,
            },
        );
        assert!(t4.draft.reviewing);
        assert!(t4.view.questions.as_ref().unwrap().can_send_all);
        assert_eq!(
            t4.view.questions.as_ref().unwrap().steps[1].summary,
            QuestionAnswerSummary::Skipped
        );

        // StepBack leaves review to last step, then step 0.
        let back1 = ask_reduce(&spec, &t4.draft, AskEvent::StepBack);
        assert!(!back1.draft.reviewing);
        assert_eq!(back1.draft.step, 1);
        let back2 = ask_reduce(&spec, &back1.draft, AskEvent::StepBack);
        assert_eq!(back2.draft.step, 0);

        let sent = ask_reduce(&spec, &t4.draft, AskEvent::SubmitQuestions);
        assert_eq!(
            sent.submit,
            Some(AskSubmit::Questions {
                responses: vec![
                    QuestionResponse {
                        picked: Vec::new(),
                        other: Some("s3cr3t".into()),
                        note: String::new(),
                    },
                    QuestionResponse::skip(),
                ],
            })
        );
    }

    #[test]
    fn form_validation_tracks_touched_and_blocks_invalid_submit() {
        let spec = AskSpec {
            key: "form-1".into(),
            body: AskSpecBody::Form(vec![
                FormField {
                    name: "token".into(),
                    title: "Token".into(),
                    description: String::new(),
                    required: true,
                    kind: FormFieldKind::Text {
                        min_length: Some(3),
                        max_length: None,
                    },
                    initial: FormValue::Text(String::new()),
                },
                FormField {
                    name: "port".into(),
                    title: "Port".into(),
                    description: String::new(),
                    required: false,
                    kind: FormFieldKind::Number {
                        integer: true,
                        minimum: Some(1.0),
                        maximum: Some(65535.0),
                    },
                    initial: FormValue::Text(String::new()),
                },
            ]),
            choices: vec![
                choice(ChoiceOutcome::Submit, true, false),
                choice(ChoiceOutcome::Decline, false, false),
            ],
            reply_instead: false,
            default_to_no: false,
        };
        let t0 = ask_draft_init(&spec, None, false);
        let f0 = t0.view.form.as_ref().unwrap();
        assert!(!f0.can_submit);
        assert_eq!(f0.problems.len(), 1);
        assert!(f0.shown_problems.is_empty());

        // Attempting submit surfaces Required inline without emitting AskSubmit.
        let t1 = ask_reduce(&spec, &t0.draft, AskEvent::SubmitForm);
        assert!(t1.submit.is_none());
        assert_eq!(t1.view.form.as_ref().unwrap().shown_problems.len(), 1);

        // Filling valid token lets submit succeed.
        let t2 = ask_reduce(
            &spec,
            &t1.draft,
            AskEvent::SetFormValue {
                field: 0,
                value: FormValue::Text("abc".into()),
            },
        );
        assert!(t2.view.form.as_ref().unwrap().can_submit);
        let t3 = ask_reduce(&spec, &t2.draft, AskEvent::SubmitForm);
        assert_eq!(
            t3.submit,
            Some(AskSubmit::Form {
                values: vec![
                    FormValue::Text("abc".into()),
                    FormValue::Text(String::new())
                ],
            })
        );
    }

    #[test]
    fn form_and_link_decline_respects_takes_note() {
        // ACP form/link declines carry `takes_note: true` and open the optional
        // note step before submitting.
        let acp_form = AskSpec {
            key: "acp-form".into(),
            body: AskSpecBody::Form(Vec::new()),
            choices: vec![
                choice(ChoiceOutcome::Submit, true, false),
                choice(ChoiceOutcome::Decline, false, true),
            ],
            reply_instead: false,
            default_to_no: false,
        };
        let t0 = ask_draft_init(&acp_form, None, false);
        let t1 = ask_reduce(&acp_form, &t0.draft, AskEvent::Choose(1));
        assert_eq!(t1.view.mode, AskMode::DenyNote);
        assert!(t1.submit.is_none());
        let t2 = ask_reduce(&acp_form, &t1.draft, AskEvent::SetNote("not now".into()));
        let t3 = ask_reduce(&acp_form, &t2.draft, AskEvent::ConfirmDeny(1));
        assert_eq!(
            t3.submit,
            Some(AskSubmit::Choice {
                choice: 1,
                note: "not now".into(),
            })
        );

        // Claude/Codex MCP form/link declines carry `takes_note: false` and
        // submit directly in one click.
        let mcp_link = AskSpec {
            key: "mcp-link".into(),
            body: AskSpecBody::Link { local_page: false },
            choices: vec![
                choice(ChoiceOutcome::OpenLink, true, false),
                choice(ChoiceOutcome::Decline, false, false),
            ],
            reply_instead: false,
            default_to_no: false,
        };
        let l0 = ask_draft_init(&mcp_link, None, false);
        let l1 = ask_reduce(&mcp_link, &l0.draft, AskEvent::Choose(1));
        assert_eq!(l1.view.mode, AskMode::Normal);
        assert_eq!(
            l1.submit,
            Some(AskSubmit::Choice {
                choice: 1,
                note: String::new(),
            })
        );
    }

    #[test]
    fn partial_question_submit_preview_default_and_skipped_note() {
        let opt = |label: &str, has_preview: bool| QuestionOptionSpec {
            label: label.into(),
            has_preview,
            recommended: false,
        };
        let spec = AskSpec {
            key: "q-partial".into(),
            body: AskSpecBody::Question(vec![
                QuestionSpec {
                    multi_select: false,
                    allow_other: false,
                    secret: false,
                    options: vec![opt("NoPreview", false), opt("WithPreview", true)],
                },
                QuestionSpec {
                    multi_select: false,
                    allow_other: false,
                    secret: false,
                    options: vec![opt("Yes", false), opt("No", false)],
                },
            ]),
            choices: Vec::new(),
            reply_instead: false,
            default_to_no: false,
        };
        let t0 = ask_draft_init(&spec, None, false);
        // Before any selection or highlight, preview_option defaults to the first preview-bearing option.
        assert_eq!(
            t0.view.questions.as_ref().unwrap().steps[0].preview_option,
            Some(1)
        );
        // Empty submission is rejected.
        assert!(
            ask_reduce(&spec, &t0.draft, AskEvent::SubmitQuestions)
                .submit
                .is_none()
        );

        // Answering only question 0 lets SubmitQuestions succeed (unanswered Q1 encodes as skipped).
        let t1 = ask_reduce(
            &spec,
            &t0.draft,
            AskEvent::ToggleOption {
                question: 0,
                option: 0,
                auto_advance: false,
                advance: StepAdvance::Sequential,
            },
        );
        let partial = ask_reduce(&spec, &t1.draft, AskEvent::SubmitQuestions);
        assert_eq!(
            partial.submit,
            Some(AskSubmit::Questions {
                responses: vec![
                    QuestionResponse {
                        picked: vec![0],
                        other: None,
                        note: String::new(),
                    },
                    QuestionResponse::skip(),
                ],
            })
        );

        // A note attached to a skipped question is preserved on submission.
        let t2 = ask_reduce(
            &spec,
            &t1.draft,
            AskEvent::SetQuestionNote {
                question: 1,
                text: "  decide later  ".into(),
            },
        );
        let t3 = ask_reduce(
            &spec,
            &t2.draft,
            AskEvent::SkipQuestion {
                question: 1,
                advance: StepAdvance::Sequential,
            },
        );
        let with_note = ask_reduce(&spec, &t3.draft, AskEvent::SubmitQuestions);
        assert_eq!(
            with_note.submit,
            Some(AskSubmit::Questions {
                responses: vec![
                    QuestionResponse {
                        picked: vec![0],
                        other: None,
                        note: String::new(),
                    },
                    QuestionResponse {
                        picked: Vec::new(),
                        other: None,
                        note: "decide later".into(),
                    },
                ],
            })
        );
    }

    #[test]
    fn preselect_recommended_picks_once_and_respects_cleared_kept_draft() {
        let spec = AskSpec {
            key: "q-rec".into(),
            body: AskSpecBody::Question(vec![
                QuestionSpec {
                    multi_select: false,
                    allow_other: true,
                    secret: false,
                    options: vec![
                        QuestionOptionSpec {
                            label: "A".into(),
                            has_preview: false,
                            recommended: false,
                        },
                        QuestionOptionSpec {
                            label: "B".into(),
                            has_preview: false,
                            recommended: true,
                        },
                    ],
                },
                QuestionSpec {
                    multi_select: true,
                    allow_other: false,
                    secret: false,
                    options: vec![
                        QuestionOptionSpec {
                            label: "X".into(),
                            has_preview: false,
                            recommended: true,
                        },
                        QuestionOptionSpec {
                            label: "Y".into(),
                            has_preview: false,
                            recommended: true,
                        },
                    ],
                },
            ]),
            choices: Vec::new(),
            reply_instead: false,
            default_to_no: false,
        };

        // Default (false) leaves nothing picked.
        let plain = ask_draft_init(&spec, None, false);
        assert!(plain.draft.questions[0].picked.is_empty());
        assert!(plain.draft.questions[1].picked.is_empty());

        // Preselect picks the first recommended option on each question.
        let pre = ask_draft_init(&spec, None, true);
        assert_eq!(pre.draft.questions[0].picked, vec![1]);
        assert_eq!(pre.draft.questions[1].picked, vec![0]);

        // Clearing the pick on question 1 and re-initializing with `kept`
        // preserves the deliberate empty selection instead of re-picking it.
        let cleared = ask_reduce(
            &spec,
            &pre.draft,
            AskEvent::ToggleOption {
                question: 1,
                option: 0,
                auto_advance: false,
                advance: StepAdvance::Sequential,
            },
        );
        assert!(cleared.draft.questions[1].picked.is_empty());
        let restored = ask_draft_init(&spec, Some(cleared.draft), true);
        assert_eq!(restored.draft.questions[0].picked, vec![1]);
        assert!(restored.draft.questions[1].picked.is_empty());
    }
}
