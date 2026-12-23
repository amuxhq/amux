//! Which agents have words waiting in their message box that were never
//! sent.
//!
//! This device's daemon keeps the drafts, and is asked for them when the
//! list is first on hand and again each time the person comes back to the
//! app: another app on the device may have kept or sent one meanwhile. The
//! chats this app holds know better than the daemon does.

use std::collections::BTreeSet;

use crate::kit::{Asked, Cx, Have, ProfileId};

#[derive(Debug, Default)]
pub(super) struct Drafts {
    /// The agents, by the ids their drafts are kept under.
    pub of: BTreeSet<Vec<u8>>,
    /// Asked since the person last came to the list.
    asked: bool,
    asking: Option<Asked<wire::ListDraftsResponse>>,
}

impl Drafts {
    pub fn settle(&mut self, profile: &ProfileId, in_front: bool, cx: &mut Cx<'_>) {
        // One that failed is asked again when they next come back.
        if let Some(Ok(listed)) = cx.landed(&mut self.asking) {
            self.of = listed.agent_ids.into_iter().collect();
        }
        let linked = matches!(cx.told().fleet(profile), Have::Have(_));
        let looking = in_front && linked && cx.facts().active;
        if looking && !self.asked {
            self.asking = Some(cx.profile(profile).ask(wire::ListDraftsRequest {}));
        }
        self.asked = looking;
    }
}
