//! What agents used, as each device answers it for its own and for those in
//! its sandboxes.

use std::collections::HashMap;

use ui_state::HostId;
use wire::GetActivityResponse;

use super::{Usage, here, in_reach};
use crate::kit::{Asked, Cx, Ms, ProfileId};

/// How long a device has to answer before the page goes on without it.
const ANSWER_WITHIN_MS: Ms = 5_000;

/// What was used over one range.
#[derive(Debug, Default)]
pub(super) struct Activity {
    asking: Option<Asking>,
    answered: Option<Answered>,
    /// The page was away since: it is asked again when it is back, and
    /// what was answered shows meanwhile.
    left: bool,
}

#[derive(Debug)]
struct Asking {
    until: Ms,
    of: Of,
    calls: Vec<(HostId, Asked<GetActivityResponse>)>,
    answers: HashMap<HostId, GetActivityResponse>,
}

#[derive(Debug)]
pub(super) struct Answered {
    /// Told from every other answer by this.
    pub(super) id: u64,
    of: Of,
    pub(super) answers: HashMap<HostId, GetActivityResponse>,
}

/// What an answer holds for: the bars' edges, and the devices' own totals
/// as it was asked.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    edges: Vec<i64>,
    mark: u64,
}

impl Answered {
    pub(super) fn edges(&self) -> &[i64] {
        &self.of.edges
    }
}

impl Activity {
    pub(super) fn answered(&self) -> Option<&Answered> {
        self.answered.as_ref()
    }

    pub(super) fn leave(&mut self) {
        self.asking = None;
        self.left = true;
    }

    /// Takes what came back. Once every device has answered, or has had its
    /// time, what is here is the answer, and the rest are missing from it.
    fn hear(&mut self, answers: &mut u64, cx: &mut Cx<'_>) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        asking
            .calls
            .retain_mut(|(host, call)| match cx.heard(call) {
                None => true,
                Some(answer) => {
                    asking
                        .answers
                        .extend(answer.ok().map(|it| (host.clone(), it)));
                    false
                }
            });
        if !asking.calls.is_empty() && cx.now < asking.until {
            cx.wake(asking.until);
            return;
        }
        *answers += 1;
        let done = self.asking.take().expect("it is being asked");
        self.answered = Some(Answered {
            id: *answers,
            of: done.of,
            answers: done.answers,
        });
        self.left = false;
    }
}

impl Usage {
    /// Keeps the range picked as the devices now have it.
    pub(super) fn ask_activity(&mut self, profile: &ProfileId, mark: u64, cx: &mut Cx<'_>) {
        for activity in self.activity.values_mut() {
            activity.hear(&mut self.answers, cx);
        }
        let activity = self.activity.entry(self.range).or_default();
        if activity.asking.is_some() {
            return;
        }
        let zone = &cx.facts().zone.0;
        let of = Of {
            edges: crate::activity_edges(self.range, cx.now, zone),
            mark,
        };
        let answered = activity.answered.as_ref();
        if !activity.left && answered.is_some_and(|answered| answered.of == of) {
            return;
        }
        let fleet = cx.told().fleet(profile).newest();
        let mut hosts = in_reach(fleet);
        // A phone runs no agents and holds what its sandboxes used all the same.
        let own = fleet.map(|fleet| here(fleet).to_vec());
        hosts.extend(own.filter(|own| !own.is_empty() && !hosts.contains(own)));
        let calls = hosts.into_iter().map(|host| {
            let edges_ms = of.edges.clone();
            let asked = cx.host(profile, &host);
            let asked = asked.ask(wire::GetActivityRequest { edges_ms });
            (host, asked)
        });
        activity.asking = Some(Asking {
            calls: calls.collect(),
            until: cx.now + ANSWER_WITHIN_MS,
            of,
            answers: HashMap::new(),
        });
        activity.hear(&mut self.answers, cx);
    }
}
