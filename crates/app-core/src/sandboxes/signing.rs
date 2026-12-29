//! Signing a program in for every sandbox: a page to open, sometimes with a
//! code to give it, and sometimes with one to bring back.

use wire::program_sign_in_card::State;
use wire::sign_in_program_request::{Begin, Step};
use wire::{ProgramSignInPage, SignInFor, SignInProgramRequest as Say};

use super::connect::ended;
use crate::kit::{Cx, Edit, Effect, Field, ProfileId, Talking};

#[derive(Debug)]
pub(super) struct Signing {
    pub(super) program: String,
    talk: Option<Talking<Say>>,
    pub(super) page: Option<ProgramSignInPage>,
    pub(super) answer: Field,
    /// What was typed is being tried.
    pub(super) checking: bool,
    pub(super) failed: Option<String>,
}

impl Signing {
    /// Asked of `here`, the device in front of the person.
    pub(super) fn begin(
        profile: &ProfileId,
        here: &[u8],
        program: String,
        cx: &mut Cx<'_>,
    ) -> Self {
        let step = Some(Step::Begin(Begin {
            program: program.clone(),
            what_for: SignInFor::Sandboxes as i32,
        }));
        Self {
            program,
            talk: Some(cx.host(profile, here).converse(Say { step })),
            page: None,
            answer: Field::default(),
            checking: false,
            failed: None,
        }
    }

    pub(super) fn typed(&mut self, edit: Edit) {
        self.answer.edit(edit);
    }

    pub(super) fn wants_answer(&self) -> bool {
        self.page.as_ref().is_some_and(|page| page.wants_answer) && self.talk.is_some()
    }

    pub(super) fn open_page(&self, cx: &mut Cx<'_>) {
        if let Some(page) = &self.page {
            cx.effect(Effect::OpenUrl(page.url.clone()));
        }
    }

    pub(super) fn copy_code(&self, cx: &mut Cx<'_>) {
        if let Some(page) = self.page.as_ref().filter(|page| !page.code.is_empty()) {
            cx.effect(Effect::Copy(page.code.clone()));
        }
    }

    pub(super) fn send(&mut self, cx: &mut Cx<'_>) {
        let typed = self.answer.words().text.trim().to_owned();
        if typed.is_empty() || self.checking || !self.wants_answer() {
            return;
        }
        if let Some(talk) = &mut self.talk {
            let step = Some(Step::Typed(typed));
            cx.say(talk, Say { step });
            self.checking = true;
        }
    }

    /// Whether it is signed in.
    pub(super) fn settle(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(talk) = &mut self.talk else {
            return false;
        };
        while let Some(said) = cx.next_of(talk) {
            match said.card.and_then(|card| card.state) {
                Some(State::Page(page)) => {
                    self.checking = false;
                    if !page.said.is_empty() {
                        self.answer.clear();
                    }
                    self.page = Some(page);
                }
                Some(State::Done(_)) => {
                    self.answer.clear();
                    return true;
                }
                Some(State::Failed(words)) => self.failed = Some(words),
                None => {}
            }
        }
        if let Some(why) = cx.ended_of(talk) {
            self.talk = None;
            self.checking = false;
            self.answer.clear();
            self.failed.get_or_insert_with(|| ended(why));
        }
        false
    }
}
