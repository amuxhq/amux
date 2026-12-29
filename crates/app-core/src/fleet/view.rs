use std::collections::BTreeSet;

use ui_state::{AgentKey, Attention, DeleteWarning, FleetState, shown_name};
use wire::{Agent, ByteKey, Filing, HostEntry};

use super::worktree::copies_go;
use super::{AgentMenu, AgentRows, Asking, Change, Fleet, FleetAct, SandboxGoing};
use crate::kit::{ChatId, Failure, Given, Have, NotSent, ProfileId, Shared, Told};
use crate::sandboxes::words;
use crate::{Act, FleetCard, FleetOnly, Offer, SectionKind, SettleWarning, Why};

/// What stands around the rows of the list.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentListView {
    pub profile: ByteKey,
    /// Those that hold an agent, in order.
    pub sections: Vec<AgentSection>,
    pub search: Given,
    /// What the list can be narrowed to, the whole of it first.
    pub scopes: Vec<AgentScope>,
    /// Back to the whole list: hidden while it is shown.
    pub show_all: Offer,
    /// Opens the first one listed.
    pub open_first: Offer,
    /// Why no agent is listed, when none is.
    pub nothing: Option<NoAgents>,
    pub highlighted: Option<AgentKey>,
    /// How many agents need the person, and how many are at work, whatever
    /// is folded or narrowed away.
    pub need_you: u32,
    pub working: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentSection {
    pub kind: SectionKind,
    /// How many agents it holds, folded or not.
    pub count: u32,
    pub folded: bool,
    /// Folds it or unfolds it. What a search finds is always shown.
    pub fold: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentScope {
    /// Nothing for the whole list.
    pub only: Option<FleetOnly>,
    /// The device's name, of one that is a device.
    pub device: Option<String>,
    pub on: bool,
    pub pick: Offer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NoAgents {
    /// The list is not here yet: there may be some.
    Unknown,
    /// There is none, and whether any other device is paired.
    None { paired: bool },
    /// None that is searched for.
    NoneFound,
}

/// What there is to say about the agents of the profile in front, wherever
/// in the app the person is.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentsView {
    pub profile: ByteKey,
    /// How many need the person.
    pub need_you: u32,
    pub question: Option<AgentQuestion>,
    pub trouble: Option<TroubleView>,
    pub notices: NoticesView,
}

/// Something asked before it is done, and what saying yes to it does.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum AgentQuestion {
    Settle {
        card: FleetCard,
        warning: SettleWarning,
        settle: Offer,
        cancel: Offer,
    },
    Rename {
        card: FleetCard,
        name: Given,
        /// Why the last try was refused. The name typed is kept.
        refused: Option<NotDone>,
        rename: Offer,
        cancel: Offer,
    },
    /// Deleting takes the chat from every device, with the agent's
    /// subagents.
    Delete {
        card: FleetCard,
        /// What goes from the disk. Nothing does where there is none.
        warning: Option<DeleteWarning>,
        /// Which files it was given go changed, in words of their own.
        copies: Option<String>,
        /// The sandbox goes with it, being the last agent there.
        sandbox: Option<SandboxGoes>,
        delete: Offer,
        cancel: Offer,
    },
}

/// What deleting a sandbox loses, said before it is.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SandboxGoes {
    /// Being looked for, which wakes it.
    pub checking: bool,
    pub words: String,
    /// Each thing nobody else has.
    pub unpushed: Vec<String>,
}

impl SandboxGoes {
    fn of(going: &SandboxGoing) -> Self {
        let said = |words: &str| Self {
            checking: false,
            words: words.to_owned(),
            unpushed: Vec::new(),
        };
        match going {
            SandboxGoing::Looking(_) => Self {
                checking: true,
                ..said("Checking for work that isn’t pushed…")
            },
            SandboxGoing::Holds(work) => match words::unpushed(work) {
                lines if lines.is_empty() => said(words::NOTHING_UNPUSHED),
                unpushed => Self {
                    unpushed,
                    ..said(words::LOSES)
                },
            },
            SandboxGoing::Unknown(why) => said(&format!("{} {why}", words::CANNOT_LOOK)),
            SandboxGoing::Gone => said("Its sandbox is gone already."),
        }
    }
}

/// Something that was asked of an agent and not done.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TroubleView {
    pub agent: AgentKey,
    pub name: String,
    pub device: String,
    pub what: Change,
    pub why: NotDone,
    pub put_away: Offer,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NotDone {
    Unreachable,
    /// The device is only reached through the relay, which this plan does
    /// not carry to. The words are the daemon's.
    NotCarried(String),
    /// The device no longer trusts this one. The words are the daemon's.
    Unpaired(String),
    /// The device's own words.
    Refused(String),
    /// The answer was lost, so it may have been done.
    MayHaveBeen,
}

/// What an app does with the system's notifications about agents. Who is
/// told, of what and when, the agent's own device decides.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct NoticesView {
    /// The agent whose chat is before the person's eyes: they need no
    /// notification of what it says.
    pub reading: Option<ChatId>,
    /// The agents of the profile in front that wait for nothing: what is
    /// still shown about them goes.
    pub answered: Shared<Vec<AgentKey>>,
}

/// An agent, as its chat shows it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentView {
    /// The last it was known by, for one that is gone.
    pub name: String,
    /// Absent once it is gone.
    pub card: Option<FleetCard>,
    pub menu: Option<AgentMenu>,
    pub doing: Option<Change>,
    /// The agent that started it, while the list holds that one.
    pub parent: Option<AgentParent>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentParent {
    pub agent: AgentKey,
    pub name: String,
}

impl NotDone {
    pub(crate) fn of(why: Failure) -> Self {
        match why {
            Failure::NotSent(NotSent::Unreachable) => Self::Unreachable,
            Failure::NotSent(NotSent::Lapsed(words)) => Self::NotCarried(words),
            Failure::NotSent(NotSent::Revoked(words)) => Self::Unpaired(words),
            Failure::Refused(error) if error.code() == wire::ErrorCode::Unavailable => {
                Self::Unreachable
            }
            Failure::Refused(error) => Self::Refused(error.message),
            Failure::Unsure(_) => Self::MayHaveBeen,
        }
    }
}

/// The device the app is on.
pub(super) fn here(fleet: &FleetState) -> &[u8] {
    fleet.here().map(HostEntry::host_id).unwrap_or_default()
}

/// Whether nothing the agent could have notified the person of is left to
/// look at. Of one whose device cannot be reached nobody can say.
fn answered(fleet: &FleetState, agent: &Agent) -> bool {
    let host = fleet.host(&agent.host_id);
    let stopped = fleet.unseen(agent) && agent.unseen_failed;
    host.is_some_and(HostEntry::current)
        && (agent.filing() == Filing::Closed
            || (ui_state::attention(agent) != Attention::NeedsYou && !stopped))
}

impl Fleet {
    /// The rows of the list, which follow on their own.
    pub fn rows(&self, profile: &ProfileId, told: &Told) -> AgentRows {
        self.list(profile, told).rows.clone()
    }

    pub fn view(&self, profile: &ProfileId, told: &Told) -> AgentListView {
        let of = |act| Act::Fleet(ByteKey(profile.clone()), act);
        let list = self.list(profile, told);
        let narrowed = self.only.is_some() || !self.search.words().is_empty();
        let sections = list.sections.iter().map(|&(section, count, folded)| {
            let turn = FleetAct::Fold {
                section,
                folded: !folded,
            };
            AgentSection {
                kind: section,
                count,
                folded,
                fold: match self.searching() {
                    true => Offer::Hidden,
                    false => Offer::Ready(of(turn)),
                },
            }
        });
        let sections: Vec<AgentSection> = sections.collect();
        AgentListView {
            nothing: match told.fleet(profile) {
                _ if !sections.is_empty() => None,
                Have::Have(_) | Have::Reconnecting(_) if narrowed => Some(NoAgents::NoneFound),
                Have::Have(fleet) | Have::Reconnecting(fleet) => {
                    let mut hosts = fleet.hosts();
                    let paired = hosts.any(|host| host.trusted().is_some() && !host.here());
                    Some(NoAgents::None { paired })
                }
                Have::Off | Have::Loading | Have::Failed(_) => Some(NoAgents::Unknown),
            },
            sections,
            search: self.search.given(),
            scopes: self.scopes(told.fleet_so_far(profile), &of),
            show_all: match narrowed {
                true => Offer::Ready(of(FleetAct::ShowAll)),
                false => Offer::Hidden,
            },
            open_first: match list.rows.first() {
                Some(row) => row.menu.open.clone(),
                None => Offer::Hidden,
            },
            highlighted: self.highlight.as_ref().map(|(agent, _)| agent.clone()),
            need_you: list.need_you,
            working: list.working,
            profile: ByteKey(profile.clone()),
        }
    }

    fn scopes(&self, fleet: Option<&FleetState>, of: &impl Fn(FleetAct) -> Act) -> Vec<AgentScope> {
        let scope = |only: Option<FleetOnly>, device: Option<String>| AgentScope {
            on: self.only == only,
            pick: Offer::Ready(of(FleetAct::Narrow(only.clone()))),
            only,
            device,
        };
        let mut scopes = vec![
            scope(None, None),
            scope(Some(FleetOnly::NeedsYou), None),
            scope(Some(FleetOnly::Working), None),
        ];
        let Some(fleet) = fleet else {
            return scopes;
        };
        let with_agents: BTreeSet<&[u8]> = fleet.roots().map(|one| &*one.host_id).collect();
        // With one device there is nothing to narrow to.
        if with_agents.len() > 1 {
            let hosts = fleet.hosts();
            let hosts = hosts.filter(|host| with_agents.contains(host.host_id()));
            scopes.extend(hosts.map(|host| {
                let only = FleetOnly::Host {
                    host: ByteKey(host.host_id().to_vec()),
                };
                scope(Some(only), Some(fleet.device_name(host)))
            }));
        }
        scopes
    }

    /// `reading` is the chat before the person's eyes.
    pub fn around(&self, profile: &ProfileId, reading: Option<ChatId>, told: &Told) -> AgentsView {
        let fleet = told.fleet_so_far(profile);
        let answered = self.answered.get(told.fleet_revision(profile), || {
            let Have::Have(fleet) = told.fleet(profile) else {
                return Vec::new();
            };
            let agents = fleet.agents().filter(|agent| answered(fleet, agent));
            agents.map(ui_state::agent_key).collect()
        });
        AgentsView {
            need_you: self.need_you(),
            question: fleet.and_then(|fleet| self.question(profile, fleet)),
            trouble: self.troubles.front().map(|trouble| {
                let device = fleet
                    .and_then(|fleet| Some(fleet.device_name(fleet.host(&trouble.agent.host)?)));
                let put_away = FleetAct::PutAwayTrouble;
                TroubleView {
                    agent: trouble.agent.clone(),
                    name: trouble.name.clone(),
                    device: device.unwrap_or_default(),
                    what: trouble.what,
                    why: trouble.why.clone(),
                    put_away: Offer::Ready(Act::Fleet(ByteKey(profile.clone()), put_away)),
                }
            }),
            notices: NoticesView { reading, answered },
            profile: ByteKey(profile.clone()),
        }
    }

    fn question(&self, profile: &ProfileId, fleet: &FleetState) -> Option<AgentQuestion> {
        let asking = self.asking.as_ref()?;
        let at = asking.agent();
        let of = |act| Offer::Ready(Act::Fleet(ByteKey(profile.clone()), act));
        let card = self.card(fleet, at)?;
        let agent = fleet.listed(at)?;
        let cancel = of(FleetAct::Cancel);
        let busy = self.doing.contains_key(at);
        Some(match asking {
            Asking::Settle(_) => AgentQuestion::Settle {
                warning: crate::settle_warning(fleet, at)?,
                settle: match busy {
                    true => Offer::Disabled(Why::Working),
                    false => of(FleetAct::SettleNow(at.clone())),
                },
                card,
                cancel,
            },
            Asking::Rename { name, refused, .. } => AgentQuestion::Rename {
                name: name.given(),
                refused: refused.clone(),
                rename: match wire::agent_name(&name.words().text) {
                    _ if busy => Offer::Disabled(Why::Working),
                    Err(problem) => Offer::Disabled(Why::NotAName(problem)),
                    Ok(_) => of(FleetAct::RenameNow(at.clone())),
                },
                card,
                cancel,
            },
            Asking::Delete {
                warning, sandbox, ..
            } => AgentQuestion::Delete {
                sandbox: sandbox.as_ref().map(SandboxGoes::of),
                delete: if !Change::Delete.suits(agent) {
                    Offer::Disabled(Why::StartedAgain)
                } else if busy || matches!(sandbox, Some(SandboxGoing::Looking(_))) {
                    Offer::Disabled(Why::Working)
                } else {
                    of(FleetAct::DeleteNow {
                        agent: at.clone(),
                        discard: warning.as_ref().is_some_and(DeleteWarning::discards),
                    })
                },
                copies: match warning {
                    Some(DeleteWarning::Goes(goes)) => copies_go(&goes.changed_copies),
                    _ => None,
                },
                warning: warning.clone(),
                card,
                cancel,
            },
        })
    }

    fn card(&self, fleet: &FleetState, at: &AgentKey) -> Option<FleetCard> {
        let mut card = crate::fleet_card(fleet, here(fleet), &at.agent)?;
        card.close_held = self.later.contains_key(at);
        Some(card)
    }

    /// What can be done to a chat's agent, once its fleet lists it: the
    /// agent's view without the card, which costs a walk of the fleet.
    pub fn agent_menu(&self, chat: &ChatId, told: &Told) -> Option<AgentMenu> {
        let fleet = told.fleet_so_far(&chat.profile)?;
        let agent = fleet.agent(&chat.agent)?;
        Some(self.menu(&chat.profile, fleet, agent))
    }

    /// An agent as its chat shows it, whatever the list is narrowed to.
    pub fn agent(&self, chat: &ChatId, told: &Told) -> Option<AgentView> {
        let at = &chat.agent;
        let fleet = told.fleet_so_far(&chat.profile);
        let agent = fleet.and_then(|fleet| fleet.agent(at));
        let known = agent.or_else(|| Some(told.session(chat)?.state().agent()))?;
        Some(AgentView {
            name: shown_name(known).to_owned(),
            card: fleet.and_then(|fleet| self.card(fleet, at)),
            menu: fleet
                .zip(agent)
                .map(|(fleet, agent)| self.menu(&chat.profile, fleet, agent)),
            doing: self.doing.get(at).map(|doing| doing.what),
            parent: fleet
                .and_then(|fleet| fleet.parent(at))
                .map(|parent| AgentParent {
                    agent: ui_state::agent_key(parent),
                    name: shown_name(parent).to_owned(),
                }),
        })
    }
}
