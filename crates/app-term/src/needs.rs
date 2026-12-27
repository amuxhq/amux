//! What stands over where the person writes, or over the list of agents,
//! with things to press: what a sandbox needs before it can start, and why
//! one is not at work. Tab gives it the keys, since the box under it takes
//! every letter.

use app_core::new_agent::{FirstSandbox, NewAgentView};
use app_core::sandboxes::{ProviderOffer, SandboxNotice};
use app_core::{Act, Offer};

/// Drawn from top to bottom in this order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Needs {
    /// Asked over the offers.
    pub asks: Option<String>,
    pub offers: Vec<ProviderOffer>,
    pub first: Option<FirstSandbox>,
    pub notice: Option<SandboxNotice>,
    /// Which of [`Needs::presses`] the keys are on.
    pub on: Option<usize>,
}

impl Needs {
    pub(crate) fn of_new_agent(page: &NewAgentView) -> Self {
        let Some(sandbox) = &page.sandbox else {
            return Self::of_notice(page.notice.as_ref());
        };
        Self {
            asks: sandbox.asks.clone(),
            offers: match sandbox.asks {
                Some(_) => sandbox.offers.clone(),
                None => Vec::new(),
            },
            first: sandbox.first.clone(),
            notice: page.notice.clone(),
            on: None,
        }
    }

    pub(crate) fn of_notice(notice: Option<&SandboxNotice>) -> Self {
        Self {
            notice: notice.cloned(),
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.asks.is_none() && self.first.is_none() && self.notice.is_none()
    }

    /// What can be pressed now, in the order it is drawn.
    pub fn presses(&self) -> Vec<&Act> {
        let offers = self.offers.iter().filter_map(|one| one.connect.as_ref());
        let offers = offers.map(|connect| &connect.act);
        let files = self.first.iter().flat_map(|first| &first.files);
        let buttons = self.notice.iter().flat_map(|notice| &notice.buttons);
        let all = offers
            .chain(files.map(|file| &file.turn))
            .chain(buttons.map(|button| &button.act));
        all.filter_map(Offer::ready).collect()
    }
}
