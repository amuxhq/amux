//! The settings flyover: Ctrl+S, then the letter of a setting, opens a
//! short list over the box being written in, which changes that setting.
//! On the New Agent page it holds everything the agent starts with; in a
//! chat, what its agent lets a client change while it runs.

use app_core::card::{EffortChoice, ModeChoice, ModelChoice, PermissionChoice, SettingsView};
use app_core::devices::Reach;
use app_core::kit::{ChatId, Cx, ProfileId, Told};
use app_core::new_agent::{
    FolderChoice, FoldersAct, Manner, NewAgentAct, NewAgentPick, NewAgentView,
};
use app_core::{Act, Body, FieldId};

use crate::TermIntent;
use crate::frame::Offer;
use crate::keys::{Code, Key};

/// A setting the flyover changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Name,
    Agent,
    Model,
    Effort,
    /// The permission and the mode, in one list, as one key steps through
    /// both.
    Controls,
    Folder,
    Device,
}

impl Setting {
    /// Words to write rather than a list to pick from.
    fn written(self) -> bool {
        matches!(self, Setting::Name | Setting::Folder)
    }
}

/// Where the flyover opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum On {
    NewAgent(ProfileId),
    Chat(ChatId),
}

impl On {
    /// The letters that name a setting after Ctrl+S.
    pub(crate) fn letters(&self) -> Vec<char> {
        match self {
            On::NewAgent(_) => vec!['n', 'a', 'm', 'e', 'p', 'd', 'w', 'h'],
            On::Chat(_) => vec!['m', 'e', 'p'],
        }
    }
}

/// An open flyover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Open {
    pub(crate) of: Setting,
    /// The choice the arrows moved to; the current one until they move.
    walk: Option<usize>,
    /// What was typed to narrow a list of agents.
    filter: String,
}

impl Open {
    pub(crate) fn written(&self) -> bool {
        self.of.written()
    }
}

/// The flyover as the frame shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Flyover {
    pub of: Setting,
    pub choices: Vec<Choice>,
    /// The choice Enter picks.
    pub walk: Option<usize>,
    /// Typed to narrow the list, where typing does.
    pub filter: Option<String>,
    /// The field that takes what is typed: a name, or a folder's path.
    pub field: Option<FieldId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub what: What,
    pub current: bool,
    pub pick: Offer,
}

/// What a choice is, for the terminal to say.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Device {
        name: String,
        reach: Reach,
    },
    /// Signed out on its device, with what its provider says to do.
    Agent {
        name: String,
        signed_out: Option<String>,
    },
    Model(ModelChoice),
    Effort(EffortChoice),
    Permission(PermissionChoice),
    Mode(ModeChoice),
    Folder(FolderChoice),
}

pub(crate) fn new_agent_view(
    body: &Body,
    profile: &ProfileId,
    manner: &Manner,
    told: &Told,
) -> Option<NewAgentView> {
    let at = body.profiles.get(profile)?;
    Some(at.new_agent.view(profile, manner, told))
}

/// The key after Ctrl+S: what the setting it names opens, or None when it
/// names none here, so it does its own job. The workspace has no list: its
/// letter turns it on or off.
pub(crate) fn open(
    on: &On,
    manner: &Manner,
    body: &mut Body,
    key: Key,
    cx: &mut Cx<'_>,
) -> Option<Option<Open>> {
    let letter = key.bare()?;
    if !on.letters().contains(&letter) {
        return None;
    }
    let of = match letter {
        'n' => Setting::Name,
        'a' => Setting::Agent,
        'm' => Setting::Model,
        'e' => Setting::Effort,
        'p' => Setting::Controls,
        'd' => Setting::Folder,
        'h' => Setting::Device,
        _ => {
            if let On::NewAgent(profile) = on
                && let Some(view) = new_agent_view(body, profile, manner, cx.told())
                && let Some(on) = view.new_workspace
            {
                let act = Act::NewAgent(profile.clone().into(), NewAgentAct::NewWorkspace(!on));
                body.act(act, cx);
            }
            return Some(None);
        }
    };
    Some(open_setting(on, manner, body, of, cx))
}

/// Opens the flyover of one setting, when it has something to pick.
pub(crate) fn open_setting(
    on: &On,
    manner: &Manner,
    body: &mut Body,
    of: Setting,
    cx: &mut Cx<'_>,
) -> Option<Open> {
    if of == Setting::Folder {
        let On::NewAgent(profile) = on else {
            return None;
        };
        let view = new_agent_view(body, profile, manner, cx.told());
        match view.as_ref().map(|view| &view.choose_folder) {
            Some(app_core::Offer::Ready(act)) => body.act(act.clone(), cx),
            _ => return None,
        }
    }
    let open = Open {
        of,
        walk: None,
        filter: String::new(),
    };
    view(on, &open, body, manner, cx.told()).map(|_| open)
}

/// What the open flyover shows, or None when there is no longer anything
/// to show: the page went, or the folders closed.
pub(crate) fn view(
    on: &On,
    open: &Open,
    body: &Body,
    manner: &Manner,
    told: &Told,
) -> Option<Flyover> {
    let mut field = None;
    let mut walk = None;
    let choices = match on {
        On::NewAgent(profile) => {
            let page = new_agent_view(body, profile, manner, told)?;
            let key = page.profile.clone();
            match open.of {
                Setting::Name => {
                    field = Some(FieldId::NewAgentName(key));
                    Vec::new()
                }
                Setting::Folder => {
                    let folders = page.folders.as_ref()?;
                    field = Some(FieldId::NewAgentFolder(key));
                    let rows = folders.groups.iter().flat_map(|group| &group.rows);
                    let mut choices = Vec::new();
                    for row in rows {
                        if row.lit {
                            walk = Some(choices.len());
                        }
                        choices.push(Choice {
                            what: What::Folder(row.folder.clone()),
                            current: row.chosen,
                            pick: row.press.clone().map(TermIntent::Act),
                        });
                    }
                    if let Some(take) = &folders.take {
                        if take.lit {
                            walk = Some(choices.len());
                        }
                        choices.push(Choice {
                            what: What::Folder(take.folder.clone()),
                            current: false,
                            pick: take.take.clone().map(TermIntent::Act),
                        });
                    }
                    choices
                }
                Setting::Device => page
                    .devices
                    .iter()
                    .map(|device| Choice {
                        what: What::Device {
                            name: device.name.clone(),
                            reach: device.reach,
                        },
                        current: device.chosen,
                        pick: device.pick.clone().map(TermIntent::Act),
                    })
                    .collect(),
                Setting::Agent => {
                    let needle = open.filter.to_lowercase();
                    page.agents
                        .iter()
                        .filter(|agent| agent.name.to_lowercase().contains(&needle))
                        .map(|agent| Choice {
                            what: What::Agent {
                                name: agent.name.clone(),
                                signed_out: agent.signed_out.clone(),
                            },
                            current: agent.chosen,
                            pick: agent.pick.clone().map(TermIntent::Act),
                        })
                        .collect()
                }
                Setting::Model | Setting::Effort | Setting::Controls => {
                    let agent = page.agents.iter().find(|agent| agent.chosen)?;
                    let settings = agent.settings.as_deref()?;
                    let pick = |pick: NewAgentPick| {
                        let agent = agent.agent.clone();
                        let act = Act::NewAgent(key.clone(), NewAgentAct::Pick { agent, pick });
                        Offer::Ready(TermIntent::Act(act))
                    };
                    settings_choices(open.of, settings, pick)
                }
            }
        }
        On::Chat(chat) => {
            let pane = body.pane(chat, told)?;
            let runs_on = &pane.card.as_ref()?.runs_on;
            let line = |what: What, current: bool, pick: &app_core::Offer| Choice {
                what,
                current,
                pick: pick.clone().map(TermIntent::Act),
            };
            match open.of {
                Setting::Model => {
                    let (older, newest): (Vec<_>, Vec<_>) =
                        runs_on.models.iter().partition(|model| model.choice.older);
                    let models = newest.into_iter().chain(older);
                    models
                        .map(|model| {
                            let current = model.choice.current;
                            line(What::Model(model.choice.clone()), current, &model.pick)
                        })
                        .collect()
                }
                Setting::Effort => runs_on
                    .efforts
                    .iter()
                    .map(|effort| {
                        let current = effort.choice.current;
                        line(What::Effort(effort.choice.clone()), current, &effort.pick)
                    })
                    .collect(),
                Setting::Controls => {
                    let permissions = runs_on.permissions.iter().map(|permission| {
                        let current = permission.choice.current;
                        line(
                            What::Permission(permission.choice.clone()),
                            current,
                            &permission.pick,
                        )
                    });
                    let modes = runs_on.modes.iter().map(|mode| {
                        line(
                            What::Mode(mode.choice.clone()),
                            mode.choice.current,
                            &mode.pick,
                        )
                    });
                    permissions.chain(modes).collect()
                }
                _ => return None,
            }
        }
    };
    if !open.of.written() && !choices.iter().any(|choice| choice.pick.ready().is_some()) {
        return None;
    }
    let last = choices.len().saturating_sub(1);
    let walk = match open.of.written() {
        true => walk,
        false => Some(
            open.walk
                .or_else(|| choices.iter().position(|choice| choice.current))
                .unwrap_or(0)
                .min(last),
        ),
    };
    Some(Flyover {
        of: open.of,
        choices,
        walk,
        filter: (open.of == Setting::Agent).then(|| open.filter.clone()),
        field,
    })
}

/// A new agent's model, effort, or permission and mode, from what its
/// device offers.
fn settings_choices(
    of: Setting,
    settings: &SettingsView,
    pick: impl Fn(NewAgentPick) -> Offer,
) -> Vec<Choice> {
    let some = |value: &str| Some(value.to_owned());
    match of {
        Setting::Model if settings.changeable.model => {
            let (older, newest): (Vec<_>, Vec<_>) =
                settings.models.iter().partition(|model| model.older);
            newest
                .into_iter()
                .chain(older)
                .map(|model| Choice {
                    what: What::Model(model.clone()),
                    current: model.current,
                    pick: pick(NewAgentPick::Model(some(&model.value))),
                })
                .collect()
        }
        Setting::Effort if settings.changeable.effort => settings
            .efforts
            .iter()
            .map(|effort| Choice {
                what: What::Effort(effort.clone()),
                current: effort.current,
                pick: pick(NewAgentPick::Effort(some(&effort.value))),
            })
            .collect(),
        Setting::Controls => {
            let mut choices = Vec::new();
            if settings.changeable.permission {
                choices.extend(settings.permissions.iter().map(|permission| Choice {
                    what: What::Permission(permission.clone()),
                    current: permission.current,
                    pick: match permission.settable {
                        true => pick(NewAgentPick::Permission(some(&permission.value))),
                        false => Offer::Hidden,
                    },
                }));
            }
            if settings.changeable.mode {
                choices.extend(settings.modes.iter().map(|mode| Choice {
                    what: What::Mode(mode.clone()),
                    current: mode.current,
                    pick: match mode.unlisted {
                        true => Offer::Hidden,
                        false => pick(NewAgentPick::Mode(some(&mode.value))),
                    },
                }));
            }
            choices
        }
        _ => Vec::new(),
    }
}

/// A key while the flyover is open. The arrows move in a list, Enter or a
/// choice's number picks and closes it, and Esc closes it unchanged. A
/// list of agents is narrowed by typing; a name or a folder is written in
/// its field, and Enter keeps it.
pub(crate) fn key(
    slot: &mut Option<Open>,
    on: &On,
    manner: &Manner,
    body: &mut Body,
    key: Key,
    cx: &mut Cx<'_>,
) {
    let Some(open) = slot.as_mut() else {
        return;
    };
    let Some(shown) = view(on, open, body, manner, cx.told()) else {
        *slot = None;
        return;
    };
    let profile = match on {
        On::NewAgent(profile) => Some(profile.clone()),
        On::Chat(_) => None,
    };
    let folders = |act: FoldersAct| {
        profile
            .clone()
            .map(|profile| Act::NewAgent(profile.into(), NewAgentAct::Folders(act)))
    };
    let plain = !key.ctrl && !key.alt;
    match open.of {
        Setting::Name => {
            if key.is(Code::Esc) || (key.is(Code::Enter) && plain) {
                *slot = None;
            }
        }
        Setting::Folder => {
            let act = match key.code {
                Code::Esc => {
                    *slot = None;
                    folders(FoldersAct::Close)
                }
                Code::Enter if plain => {
                    let page = profile
                        .as_ref()
                        .and_then(|profile| new_agent_view(body, profile, manner, cx.told()));
                    let enter = page.and_then(|page| page.folders).map(|at| at.enter);
                    enter.and_then(|enter| enter.ready().cloned())
                }
                Code::Up => folders(FoldersAct::Move(-1)),
                Code::Down => folders(FoldersAct::Move(1)),
                _ => None,
            };
            if let Some(act) = act {
                body.act(act, cx);
            }
        }
        _ => {
            let filtering = shown.filter.is_some();
            let walk = shown.walk.unwrap_or(0);
            let last = shown.choices.len().saturating_sub(1);
            let picked = match key.code {
                Code::Esc => {
                    *slot = None;
                    return;
                }
                Code::Up => {
                    open.walk = Some(walk.saturating_sub(1));
                    return;
                }
                Code::Down => {
                    open.walk = Some((walk + 1).min(last));
                    return;
                }
                Code::Char('k') if plain && !filtering => {
                    open.walk = Some(walk.saturating_sub(1));
                    return;
                }
                Code::Char('j') if plain && !filtering => {
                    open.walk = Some((walk + 1).min(last));
                    return;
                }
                Code::Enter if plain => shown.choices.get(walk),
                Code::Char(digit @ '1'..='9') if plain && !filtering => {
                    shown.choices.get(digit as usize - '1' as usize)
                }
                Code::Backspace if filtering => {
                    open.filter.pop();
                    open.walk = None;
                    return;
                }
                Code::Char(c) if plain && filtering => {
                    open.filter.push(c);
                    open.walk = Some(0);
                    return;
                }
                _ => return,
            };
            if let Some(TermIntent::Act(act)) = picked.and_then(|choice| choice.pick.ready()) {
                let act = act.clone();
                *slot = None;
                body.act(act, cx);
            }
        }
    }
}
