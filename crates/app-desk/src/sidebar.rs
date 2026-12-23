//! The list of agents' own keys: the arrows going down it through the New
//! Agent page and the chats, the search, and the settled agents.

use app_core::fleet::{AgentRow, FleetAct, Walk as Arrow};
use app_core::kit::{ChatId, Cx, Shared, Told};
use app_core::{Act, AgentKey, Body, ByteKey, SectionKind};

use crate::SidebarAct;
use crate::keys::Owed;
use crate::place::{Place, Rail};

/// A place the arrows stop at: the New Agent page, or an agent's chat.
type Stop = Option<AgentKey>;

impl Place {
    /// What the arrows go through, in the list's order: the New Agent page
    /// first, but among the settled agents and while searching.
    pub(crate) fn stops(&self, body: &Body, told: &Told) -> Vec<Stop> {
        let Some(profile) = &self.front else {
            return Vec::new();
        };
        let Some(at) = body.profiles.get(profile) else {
            return Vec::new();
        };
        let settled = self.walk().is_some_and(|walk| walk.settled);
        let rows = at.fleet.rows(profile, told);
        // A search finds the settled ones among the others.
        let searching = at.fleet.searching();
        let listed = rows
            .iter()
            .filter(|row| searching || (row.section == SectionKind::Closed) == settled);
        let agents = listed.map(|row: &Shared<AgentRow>| Some(row.row.card.agent.clone()));
        let new_agent = !settled && !searching;
        new_agent
            .then_some(None)
            .into_iter()
            .chain(agents)
            .collect()
    }

    /// The stop lit: the open chat's agent, or the head of its family when
    /// only that is listed.
    pub(crate) fn lit(&self, stops: &[Stop], told: &Told) -> Option<Stop> {
        let Some(chat) = self.centre() else {
            return stops.contains(&None).then_some(None);
        };
        let head = told
            .fleet_so_far(&chat.profile)
            .map(|it| it.root(&chat.agent));
        [Some(chat.agent.clone()), head]
            .into_iter()
            .find(|agent| agent.is_some() && stops.contains(agent))
    }

    fn arrow(&mut self, body: &mut Body, arrow: Arrow, cx: &Cx<'_>) -> bool {
        let stops = self.stops(body, cx.told());
        let Some(last) = stops.len().checked_sub(1) else {
            return false;
        };
        let at = self.lit(&stops, cx.told());
        let at = at.and_then(|lit| stops.iter().position(|stop| *stop == lit));
        let to = match (arrow, at) {
            (Arrow::Down, None) => 0,
            (Arrow::Down, Some(at)) => (at + 1).min(last),
            (Arrow::Up, None) => last,
            (Arrow::Up, Some(at)) => at.saturating_sub(1),
        };
        self.stop_at(body, stops[to].clone(), cx);
        true
    }

    fn stop_at(&mut self, body: &mut Body, stop: Stop, cx: &Cx<'_>) {
        match (stop, self.front.clone()) {
            (Some(agent), Some(profile)) => {
                let chat = ChatId { profile, agent };
                self.open(body, chat, cx.told());
            }
            _ => self.open_new_agent(body),
        }
    }

    pub(crate) fn sidebar(&mut self, body: &mut Body, act: SidebarAct, cx: &mut Cx<'_>) {
        let profile = self.front.clone();
        let fleet = |body: &mut Body, act: FleetAct, cx: &mut Cx<'_>| {
            if let Some(profile) = &profile {
                body.act(Act::Fleet(ByteKey(profile.clone()), act), cx);
            }
        };
        match act {
            SidebarAct::Toggle => {
                self.toggle_sidebar();
                // What was typed in is behind it.
                if self.list_alone() {
                    self.owe(Owed::Agents, cx);
                }
            }
            SidebarAct::Fits(fits) => self.fit(fits),
            SidebarAct::Settled(settled) => {
                if let Some(walk) = self.walk_mut() {
                    walk.settled = settled;
                }
                // No list is narrowed by words the person cannot see.
                fleet(body, FleetAct::ShowAll, cx);
                let fold = FleetAct::Fold {
                    section: SectionKind::Closed,
                    folded: !settled,
                };
                fleet(body, fold, cx);
                self.owe(Owed::Agents, cx);
            }
            SidebarAct::Walk(arrow) => {
                if self.arrow(body, arrow, cx) {
                    self.owe(Owed::Agents, cx);
                }
            }
            SidebarAct::Step(arrow) => {
                if self.arrow(body, arrow, cx) {
                    self.owe(Owed::Words, cx);
                }
            }
            SidebarAct::IntoList => {
                let stops = self.stops(body, cx.told());
                let lit = self.lit(&stops, cx.told()).flatten();
                let first = stops.into_iter().flatten().next();
                if let Some(agent) = lit.or(first) {
                    self.stop_at(body, Some(agent), cx);
                }
                self.owe(Owed::Agents, cx);
            }
            SidebarAct::OpenFound => {
                let first = self.stops(body, cx.told()).into_iter().flatten().next();
                if first.is_some() {
                    self.stop_at(body, first, cx);
                    fleet(body, FleetAct::ShowAll, cx);
                    self.owe(Owed::Words, cx);
                }
            }
            SidebarAct::Enter => {
                fleet(body, FleetAct::ShowAll, cx);
                self.owe(Owed::Words, cx);
            }
            SidebarAct::LeaveSearch => {
                fleet(body, FleetAct::ShowAll, cx);
                self.owe(Owed::Agents, cx);
            }
            SidebarAct::Find => {
                self.show(Rail::Agents);
                self.bring_sidebar();
                if let Some(walk) = self.walk_mut()
                    && walk.settled
                {
                    walk.settled = false;
                    let fold = FleetAct::Fold {
                        section: SectionKind::Closed,
                        folded: true,
                    };
                    fleet(body, fold, cx);
                }
                self.owe(Owed::Search, cx);
            }
        }
    }
}
