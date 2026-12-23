use std::collections::{BTreeSet, HashMap};

use ui_state::{AgentKey, FleetState};
use wire::{Agent, ByteKey, Kind};

use super::{Change, Fleet, FleetAct};
use crate::kit::{Keyed, ProfileId, RowsMoved, Shared, Told, memos_off};
use crate::{Act, FleetFilter, FleetOnly, FleetRow, Offer, SectionKind, SessionLine, Why};

/// The agents listed, in order, those of every section that is unfolded one
/// after the other.
pub type AgentRows = Shared<Vec<Shared<AgentRow>>>;
pub type AgentsMoved = RowsMoved<AgentRow>;

/// An agent the list shows.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentRow {
    pub section: SectionKind,
    pub row: FleetRow,
    /// What was asked of it and not answered yet.
    pub doing: Option<Change>,
    pub menu: AgentMenu,
}

impl Keyed for AgentRow {
    type Id = AgentKey;
    fn id(&self) -> AgentKey {
        self.row.card.agent.clone()
    }
}

/// What can be done to an agent, from its row and from its chat alike.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentMenu {
    pub open: Offer,
    pub pin: Offer,
    pub unpin: Offer,
    pub settle: Offer,
    /// Takes back a settle that waits for the agent's device.
    pub cancel_settle: Offer,
    /// Back among the others, without starting it.
    pub put_back: Offer,
    pub rename: Offer,
    /// Only of one that is settled: deleting comes after.
    pub delete: Offer,
    /// Its folder in the person's own app for folders, or their editor;
    /// only where the folder is on this device.
    pub open_folder: Offer,
    /// Its folder shown where the system keeps files, as Finder does.
    pub reveal_folder: Offer,
}

/// The list as it was last built.
#[derive(Debug, PartialEq)]
pub(super) struct List {
    pub rows: AgentRows,
    /// Each with how many agents it holds and whether it is folded.
    pub sections: Vec<(SectionKind, u32, bool)>,
    pub need_you: u32,
    pub working: u32,
}

/// Everything the list is built from.
#[derive(Debug, PartialEq)]
pub(super) struct Key {
    fleet: u64,
    lines: u64,
    words: String,
    only: Option<FleetOnly>,
    folds: HashMap<SectionKind, bool>,
    doing: Vec<(AgentKey, Change)>,
    later: Vec<AgentKey>,
    open: BTreeSet<AgentKey>,
    drafts: BTreeSet<Vec<u8>>,
}

/// What each agent's session says for its row, read again only once the
/// session has said something.
#[derive(Debug, Default)]
pub(super) struct Lines {
    of: HashMap<AgentKey, SessionLine>,
    read_at: HashMap<AgentKey, u64>,
    /// Moves when a row would read differently, which is far less often
    /// than an agent says something.
    revision: u64,
}

impl Lines {
    fn read(&mut self, profile: &ProfileId, told: &Told) {
        let sessions = told.sessions().filter(|(chat, _)| chat.profile == *profile);
        let mut gone: BTreeSet<AgentKey> = self.of.keys().cloned().collect();
        for (chat, session) in sessions {
            let (agent, state) = (&chat.agent, session.state());
            gone.remove(agent);
            let now = state.revision();
            if self.read_at.get(agent) == Some(&now) && !memos_off() {
                continue;
            }
            self.read_at.insert(agent.clone(), now);
            let line = crate::session_line(state);
            if self.of.get(agent) != Some(&line) {
                self.of.insert(agent.clone(), line);
                self.revision += 1;
            }
        }
        for agent in gone {
            self.of.remove(&agent);
            self.read_at.remove(&agent);
            self.revision += 1;
        }
    }
}

impl Fleet {
    pub(super) fn list(&self, profile: &ProfileId, told: &Told) -> Shared<List> {
        let mut lines = self.lines.borrow_mut();
        lines.read(profile, told);
        let doing = self.doing.iter();
        let key = Key {
            fleet: told.fleet_revision(profile),
            lines: lines.revision,
            words: self.search.words().text.trim().to_owned(),
            only: self.only.clone(),
            folds: self.folds.clone(),
            doing: doing.map(|(at, doing)| (at.clone(), doing.what)).collect(),
            later: self.later.keys().cloned().collect(),
            open: self.open.clone(),
            drafts: self.drafts.of.clone(),
        };
        self.built.get(key, || match told.fleet_so_far(profile) {
            Some(fleet) => self.build(profile, fleet, &lines.of),
            None => List {
                rows: AgentRows::default(),
                sections: Vec::new(),
                need_you: 0,
                working: 0,
            },
        })
    }

    fn build(
        &self,
        profile: &ProfileId,
        fleet: &FleetState,
        lines: &HashMap<AgentKey, SessionLine>,
    ) -> List {
        let here = super::view::here(fleet);
        let filter = FleetFilter {
            words: self.search.words().text.clone(),
            only: self.only.clone(),
        };
        let keep = |agent: &Agent| filter.keeps(fleet, here, agent);
        let view = crate::fleet_view(fleet, here, lines, &keep);
        let mut rows = Vec::new();
        let mut sections = Vec::new();
        for section in view.sections {
            let folds = self.folds.get(&section.kind).copied();
            let folded = folds.unwrap_or(section.folded_by_default) && !self.searching();
            sections.push((section.kind, section.families, folded));
            // Where the person is stays in sight, though the section it is
            // in is folded away.
            let shown = |row: &FleetRow| {
                !folded
                    || (section.kind == SectionKind::Working && self.open.contains(&row.card.agent))
            };
            for mut row in section.rows.into_iter().filter(shown) {
                let at = &row.card.agent;
                let Some(agent) = fleet.agent(at) else {
                    continue;
                };
                row.card.close_held = self.later.contains_key(at);
                let drafted = self.drafts.of.contains(&at.agent[..]);
                row.card.draft = drafted && !self.open.contains(at);
                // The person picked the device these are all on.
                if matches!(self.only, Some(FleetOnly::Host { .. })) {
                    row.card.place_and_device.clone_from(&row.card.place);
                }
                rows.push(Shared::new(AgentRow {
                    section: section.kind,
                    doing: self.doing.get(at).map(|doing| doing.what),
                    menu: self.menu(profile, fleet, agent),
                    row,
                }));
            }
        }
        List {
            rows: Shared::new(rows),
            sections,
            need_you: view.need_you,
            working: view.working,
        }
    }

    /// Whether anything at all is typed in the search, if only spaces.
    pub fn typed(&self) -> bool {
        !self.search.words().text.is_empty()
    }

    /// Whether words narrow the list. Whatever they find is shown, folded
    /// away or not.
    pub fn searching(&self) -> bool {
        !self.search.words().is_blank()
    }

    pub(super) fn menu(&self, profile: &ProfileId, fleet: &FleetState, agent: &Agent) -> AgentMenu {
        let at = ui_state::agent_key(agent);
        let of = |act: fn(AgentKey) -> FleetAct| {
            Offer::Ready(Act::Fleet(ByteKey(profile.clone()), act(at.clone())))
        };
        let offer = |what: Change, act: fn(AgentKey) -> FleetAct| {
            if !what.suits(agent) {
                Offer::Hidden
            } else if fleet.listed(&at).is_none() {
                Offer::Disabled(Why::Starting)
            } else if self.doing.contains_key(&at) {
                Offer::Disabled(Why::Working)
            } else {
                of(act)
            }
        };
        let waits = self.later.contains_key(&at);
        let here = fleet
            .here()
            .is_some_and(|here| here.host_id() == at.host.as_slice());
        let folder = |act: fn(AgentKey) -> FleetAct| match here && !agent.folder.is_empty() {
            true => of(act),
            false => Offer::Hidden,
        };
        AgentMenu {
            open: match agent.kind() {
                Kind::Unspecified => Offer::Disabled(Why::NeedsUpdate),
                _ => of(FleetAct::Open),
            },
            pin: offer(Change::Pin, FleetAct::Pin),
            unpin: offer(Change::Unpin, FleetAct::Unpin),
            settle: match waits {
                true => Offer::Hidden,
                false => offer(Change::Settle, FleetAct::Settle),
            },
            cancel_settle: match waits {
                true => of(FleetAct::CancelSettle),
                false => Offer::Hidden,
            },
            put_back: offer(Change::PutBack, FleetAct::PutBack),
            rename: offer(Change::Rename, FleetAct::Rename),
            delete: offer(Change::Delete, FleetAct::Delete),
            open_folder: folder(FleetAct::OpenFolder),
            reveal_folder: folder(FleetAct::RevealFolder),
        }
    }
}
