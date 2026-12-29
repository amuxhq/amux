//! What stands over where the person writes, or over the list of agents,
//! with things to press: what a sandbox needs before it can start, and why
//! one is not at work. Tab gives it the keys, since the box under it takes
//! every letter.

use app_core::new_agent::{NeedsCard, NewAgentView};
use app_core::sandboxes::{SandboxButton, SandboxNotice};
use app_core::{Act, ChatPane, Offer};

/// Drawn from top to bottom in this order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Needs {
    pub card: Option<NeedsCard>,
    pub notice: Option<SandboxNotice>,
    /// Which of [`Needs::presses`] the keys are on.
    pub on: Option<usize>,
}

impl Needs {
    pub(crate) fn of_new_agent(page: &NewAgentView) -> Self {
        Self {
            card: page.sandbox.as_ref().and_then(|it| it.needs.clone()),
            ..Self::of_notice(page.notice.as_ref())
        }
    }

    pub(crate) fn of_notice(notice: Option<&SandboxNotice>) -> Self {
        Self {
            notice: notice.cloned(),
            ..Self::default()
        }
    }

    /// What a chat says of its sandbox, else of the keys its agent uses.
    pub(crate) fn of_chat(chat: &ChatPane) -> Self {
        let used = chat.keys_in_use.as_ref().map(|it| {
            let doing = it.doing.iter().map(|said| format!("Sending {said}"));
            let mut said = it.reading.iter().cloned().chain(doing);
            SandboxNotice {
                title: said.next().unwrap_or_default(),
                detail: Some(said.collect::<Vec<_>>().join("\n")).filter(|more| !more.is_empty()),
                waits: true,
                starts_from_ms: None,
                buttons: match it.stop {
                    Offer::Hidden => Vec::new(),
                    ref stop => vec![SandboxButton {
                        label: "Stop".to_owned(),
                        act: stop.clone(),
                    }],
                },
            }
        });
        Self::of_notice(chat.sandbox.as_ref().or(used.as_ref()))
    }

    pub fn is_empty(&self) -> bool {
        self.card.is_none() && self.notice.is_none()
    }

    /// What can be pressed now, in the order it is drawn.
    pub fn presses(&self) -> Vec<&Act> {
        let buttons = self.notice.iter().flat_map(|notice| &notice.buttons);
        let buttons = buttons.filter_map(|button| button.act.ready());
        let card = self.card.iter().flat_map(NeedsCard::presses);
        card.chain(buttons).collect()
    }
}
