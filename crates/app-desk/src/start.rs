//! What the app comes back to when it starts, and the size code is set at.
//!
//! An app always opens on the New Agent page, but for one that restarted
//! into an update: that one opens the chat that was open, unless the person
//! has done something in the meantime.

use app_core::kit::{ChatId, Cx, Effect, Have};
use app_core::{AgentKey, Body};

use crate::place::Place;

/// Where a restart leaves what it is to come back to.
const RESUME: &str = "desk/resume";
const CODE_SIZE: &str = "desk/code-size";
const LIST_BESIDE: &str = "desk/list-beside";

/// The size code is set at in files, reviews and terminals, and its bounds.
pub const CODE_USUAL: u32 = 14;
const CODE_LEAST: u32 = 8;
const CODE_MOST: u32 = 28;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CodeStep {
    Larger,
    Smaller,
    Usual,
}

#[derive(Debug)]
pub(crate) struct Start {
    asked: bool,
    /// The chat to open once its profile knows its agent.
    resume: Option<ChatId>,
    pub code_size: u32,
    /// The list of files stands beside a review and an open file.
    pub list_beside: bool,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            asked: false,
            resume: None,
            code_size: CODE_USUAL,
            list_beside: true,
        }
    }
}

impl Start {
    /// The person did something: what was open before the restart is no
    /// longer what they want.
    pub fn touched(&mut self) {
        self.resume = None;
    }

    pub fn list_beside(&mut self, beside: bool, cx: &mut Cx<'_>) {
        self.list_beside = beside;
        cx.effect(Effect::Keep {
            name: LIST_BESIDE.to_owned(),
            bytes: Some(beside.to_string().into_bytes()),
        });
    }

    pub fn step_code(&mut self, step: CodeStep, cx: &mut Cx<'_>) {
        self.code_size = match step {
            CodeStep::Larger => self.code_size + 1,
            CodeStep::Smaller => self.code_size.saturating_sub(1),
            CodeStep::Usual => CODE_USUAL,
        }
        .clamp(CODE_LEAST, CODE_MOST);
        cx.effect(Effect::Keep {
            name: CODE_SIZE.to_owned(),
            bytes: Some(self.code_size.to_string().into_bytes()),
        });
    }
}

impl Place {
    /// What the app kept for itself is read once, as it starts.
    pub(crate) fn settle_start(&mut self, body: &mut Body, cx: &mut Cx<'_>) -> bool {
        if !self.start.asked {
            self.start.asked = true;
            for name in [RESUME, CODE_SIZE, LIST_BESIDE] {
                cx.effect(Effect::ReadKept {
                    name: name.to_owned(),
                });
            }
        }
        if let Some(Some(bytes)) = cx.kept(CODE_SIZE) {
            let size = String::from_utf8_lossy(&bytes).parse().ok();
            self.start.code_size = size.unwrap_or(CODE_USUAL).clamp(CODE_LEAST, CODE_MOST);
        }
        if let Some(Some(bytes)) = cx.kept(LIST_BESIDE) {
            self.start.list_beside = bytes != b"false";
        }
        if let Some(kept) = cx.kept(RESUME) {
            // Once only: a later start is an ordinary one.
            cx.effect(Effect::Keep {
                name: RESUME.to_owned(),
                bytes: None,
            });
            self.start.resume = kept.and_then(|bytes| read_chat(&bytes));
            if cx.facts().pressed.is_some() {
                self.start.resume = None;
            }
            if let Some(chat) = &self.start.resume {
                body.accounts.switch(chat.profile.clone());
            }
        }
        if cx.facts().pressed.is_some() {
            self.start.resume = None;
        }
        let Some(chat) = self.start.resume.clone() else {
            return false;
        };
        let Have::Have(fleet) = cx.told().fleet(&chat.profile) else {
            return false;
        };
        self.start.resume = None;
        if fleet.agent(&chat.agent).is_none() {
            return false;
        }
        let told = cx.told();
        self.open(body, chat, told);
        true
    }

    /// What the next run is to come back to, as this one restarts.
    pub(crate) fn keep_resume(&self, cx: &mut Cx<'_>) {
        let bytes = self.chat_shown().map(write_chat);
        cx.effect(Effect::Keep {
            name: RESUME.to_owned(),
            bytes,
        });
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let pairs = (0..text.len()).step_by(2);
    pairs
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// A chat as a line: its profile, its agent's device and the agent, in hex.
fn write_chat(chat: &ChatId) -> Vec<u8> {
    let AgentKey { host, agent } = &chat.agent;
    format!("{} {} {}", hex(&chat.profile), hex(host), hex(agent)).into_bytes()
}

fn read_chat(bytes: &[u8]) -> Option<ChatId> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut parts = text.split(' ').map(unhex);
    let (profile, host, agent) = (parts.next()??, parts.next()??, parts.next()??);
    Some(ChatId {
        profile,
        agent: AgentKey { host, agent },
    })
}
