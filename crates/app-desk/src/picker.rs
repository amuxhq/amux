//! The panel an agent's model, effort, permission and mode are picked from:
//! that of the open chat's agent, or of one about to be started, with the
//! agents it could be beside.
//!
//! The pointer and the arrow keys share what is lit. An agent lit shows its
//! models, and a model lit its efforts, without choosing either; what is
//! picked under them is picked together with them.

use app_core::card::{AgentSetting, CardAct};
use app_core::kit::{ChatId, Cx, Edit, Field, Given, Offer, Told};
use app_core::new_agent::NewAgentAct;
use app_core::{
    Act, Body, ByteKey, EffortChoice, ModeChoice, ModelChoice, NewAgentPick, PermissionChoice,
    SettingChange, SettingsView,
};

use crate::DeskIntent;
use crate::place::Place;
use crate::screen::DeskOffer;

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PickerAct {
    /// What models are searched for.
    Typed(Edit),
    /// The pointer comes onto a row.
    Point(PickerRow),
    Move(PickerWay),
    /// Picks the row that is lit, or opens the older models.
    Enter,
    Pick(PickerRow),
    /// Opens it on the New Agent page, at this setting.
    PickFrom(AgentSetting),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PickerWay {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PickerRow {
    /// An agent a new one could be, by its provider's id.
    Agent(String),
    Model(String),
    /// Opens the models a newer one of their line replaced, or closes them.
    Older,
    Effort(String),
    Permission(String),
    Mode(String),
}

/// Whose settings are picked.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PickerFor {
    Chat(ChatId),
    /// The New Agent page of this profile.
    NewAgent(ByteKey),
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PickerView {
    pub whose: PickerFor,
    pub words: Given,
    /// Empty where there is only one.
    pub agents: Vec<PickerAgent>,
    pub models: Vec<PickerModel>,
    /// Why no model is listed.
    pub none: Option<NoModels>,
    pub older: Option<PickerOlder>,
    /// What there is to pick beside the models: of the model that is lit, or
    /// else of the one in force.
    pub beside: Vec<PickerBeside>,
    /// One more for each arrow pressed: what is lit then is brought into
    /// sight, as it is not where the pointer lit it.
    pub moved: u32,
    pub close: DeskOffer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PickerAgent {
    pub agent: String,
    pub name: String,
    pub signed_out: bool,
    pub chosen: bool,
    pub lit: bool,
    pub pick: DeskOffer,
}

/// `pick` is there for what the agent lets be changed.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PickerModel {
    pub choice: ModelChoice,
    pub chosen: bool,
    pub lit: bool,
    pub pick: DeskOffer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NoModels {
    /// They are still being asked for.
    Loading,
    NoneListed,
    /// None of them is what is searched for.
    NoneFound,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PickerOlder {
    pub count: u32,
    pub open: bool,
    pub lit: bool,
    pub turn: DeskOffer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PickerBeside {
    pub what: Beside,
    pub chosen: bool,
    pub lit: bool,
    pub pick: DeskOffer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum Beside {
    Effort(EffortChoice),
    Permission(PermissionChoice),
    Mode(ModeChoice),
}

impl Beside {
    pub fn row(&self) -> PickerRow {
        match self {
            Beside::Effort(it) => PickerRow::Effort(it.value.clone()),
            Beside::Permission(it) => PickerRow::Permission(it.value.clone()),
            Beside::Mode(it) => PickerRow::Mode(it.value.clone()),
        }
    }

    fn current(&self) -> bool {
        match self {
            Beside::Effort(it) => it.current,
            Beside::Permission(it) => it.current,
            Beside::Mode(it) => it.current,
        }
    }

    fn setting(&self) -> AgentSetting {
        match self {
            Beside::Effort(_) => AgentSetting::Effort,
            Beside::Permission(_) => AgentSetting::Permission,
            Beside::Mode(_) => AgentSetting::Mode,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Column {
    Agents,
    #[default]
    Models,
    Beside,
}

/// How far the person is in it, from when it opens until it closes.
#[derive(Debug, Default)]
pub(crate) struct Picker {
    whose: Option<PickerFor>,
    words: Field,
    /// The one the arrow keys go up and down in.
    column: Column,
    agent: Option<String>,
    /// A model, or the older ones' row.
    model: Option<PickerRow>,
    beside: Option<PickerRow>,
    older: bool,
    moved: u32,
}

/// What there is to pick from now.
struct Listed {
    whose: PickerFor,
    /// Each agent it could be, by its id, with its name and whether it is
    /// signed out.
    agents: Vec<(String, String, bool)>,
    /// The one it is to be.
    chosen: Option<String>,
    /// Of the agent whose models are listed.
    settings: Option<SettingsView>,
}

impl Listed {
    /// Of the open chat or the New Agent page, where its list is open, with
    /// the settings of `lit` in place of those of the agent it is to be.
    fn of(place: &Place, body: &Body, told: &Told, lit: Option<&str>) -> Option<Self> {
        if let Some(chat) = place.chat_shown() {
            body.chats.get(chat)?.card.picking()?;
            return Some(Self {
                whose: PickerFor::Chat(chat.clone()),
                agents: Vec::new(),
                chosen: None,
                settings: Some(app_core::settings(told.session(chat)?.state())),
            });
        }
        let profile = place.front.as_ref().filter(|_| place.new_agent_shown())?;
        let page = &body.profiles.get(profile)?.new_agent;
        let agents = page.picking(profile, told)?;
        let chosen = agents.iter().find(|it| it.chosen);
        let shown = agents.iter().find(|it| Some(&*it.agent) == lit);
        let settings = shown.or(chosen).and_then(|it| it.settings.as_deref());
        Some(Self {
            whose: PickerFor::NewAgent(ByteKey(profile.clone())),
            chosen: chosen.map(|it| it.agent.clone()),
            settings: settings.cloned(),
            agents: (agents.iter())
                .map(|it| (it.agent.clone(), it.name.clone(), it.signed_out.is_some()))
                .collect(),
        })
    }

    fn set(&self, agent: Option<&str>, change: SettingChange) -> Act {
        match &self.whose {
            PickerFor::Chat(chat) => Act::Card(chat.clone(), CardAct::Set(change)),
            PickerFor::NewAgent(profile) => {
                let agent = agent.unwrap_or_default().to_owned();
                let pick = match change {
                    SettingChange::Model(it) => NewAgentPick::Model(Some(it)),
                    SettingChange::Effort(it) => NewAgentPick::Effort(Some(it)),
                    SettingChange::Permission(it) => NewAgentPick::Permission(Some(it)),
                    SettingChange::Mode(it) => NewAgentPick::Mode(Some(it)),
                };
                Act::NewAgent(profile.clone(), NewAgentAct::Pick { agent, pick })
            }
        }
    }

    fn close(&self) -> Act {
        match &self.whose {
            PickerFor::Chat(chat) => Act::Card(chat.clone(), CardAct::StopPicking),
            PickerFor::NewAgent(profile) => {
                Act::NewAgent(profile.clone(), NewAgentAct::Picking(false))
            }
        }
    }
}

impl Picker {
    /// Another agent than the chosen one is lit, and it is its models that
    /// are listed.
    fn previews(&self, listed: &Listed) -> bool {
        self.agent.is_some() && self.agent != listed.chosen
    }

    fn sought(&self) -> String {
        self.words.words().text.trim().to_lowercase()
    }

    fn models(&self, listed: &Listed) -> Vec<ModelChoice> {
        let all = listed.settings.iter().flat_map(|it| &it.models);
        let sought = self.sought();
        if sought.is_empty() {
            let (older, newer): (Vec<_>, Vec<_>) = all.cloned().partition(|it| it.older);
            return newer
                .into_iter()
                .chain(older.into_iter().filter(|_| self.older))
                .collect();
        }
        let found = |it: &&ModelChoice| {
            let mut said = [&it.display_name, &it.description, &it.value].into_iter();
            said.any(|said| said.to_lowercase().contains(&sought))
        };
        all.filter(found).cloned().collect()
    }

    /// How many models are behind the row that opens them, where there is
    /// one.
    fn tucked_away(&self, listed: &Listed) -> Option<usize> {
        let all = listed.settings.iter().flat_map(|it| &it.models);
        let count = all.filter(|it| it.older).count();
        (count > 0 && self.sought().is_empty()).then_some(count)
    }

    fn model_rows(&self, listed: &Listed) -> Vec<PickerRow> {
        let models = self.models(listed).into_iter();
        let models = models.map(|it| PickerRow::Model(it.value));
        let older = self.tucked_away(listed).map(|_| PickerRow::Older);
        models.chain(older).collect()
    }

    /// The model whose efforts are listed: the one lit, or the one in force.
    fn at<'a>(&self, listed: &'a Listed) -> Option<&'a ModelChoice> {
        let all = || listed.settings.iter().flat_map(|it| &it.models);
        let lit = match &self.model {
            Some(PickerRow::Model(lit)) => all().find(|it| it.value == *lit),
            _ => None,
        };
        lit.or_else(|| all().find(|it| it.current))
    }

    fn beside(&self, listed: &Listed) -> Vec<Beside> {
        let Some(settings) = &listed.settings else {
            return Vec::new();
        };
        let efforts = match self.at(listed) {
            Some(model) if !model.current => {
                let efforts = model.efforts.iter().map(|value| EffortChoice {
                    value: value.clone(),
                    current: false,
                    default: model.default_effort.as_ref() == Some(value),
                    unlisted: false,
                });
                efforts.collect()
            }
            _ => settings.efforts.clone(),
        };
        let permissions = settings.permissions.iter();
        let permissions = permissions.filter(|it| it.settable || it.current);
        let modes = settings.modes.iter().filter(|it| !it.unlisted);
        (efforts.into_iter().map(Beside::Effort))
            .chain(permissions.cloned().map(Beside::Permission))
            .chain(modes.cloned().map(Beside::Mode))
            .collect()
    }

    /// Whether picking it changes anything here.
    fn can(&self, listed: &Listed, row: &PickerRow) -> bool {
        let Some(can) = listed.settings.as_ref().map(|it| &it.changeable) else {
            return matches!(row, PickerRow::Agent(_));
        };
        match row {
            PickerRow::Agent(_) | PickerRow::Older => true,
            PickerRow::Model(_) => can.model,
            PickerRow::Effort(_) => {
                let in_force = self.at(listed).is_some_and(|it| it.current);
                match in_force && !self.previews(listed) {
                    true => can.effort,
                    false => can.model,
                }
            }
            PickerRow::Permission(value) => {
                let all = listed.settings.iter().flat_map(|it| &it.permissions);
                can.permission && all.clone().any(|it| it.value == *value && it.settable)
            }
            PickerRow::Mode(_) => can.mode,
        }
    }

    /// What picking it does, one after another: an agent or a model that is
    /// only lit is chosen with what is picked under it.
    fn pick(&mut self, listed: &Listed, row: &PickerRow) -> Vec<Act> {
        if !self.can(listed, row) {
            return Vec::new();
        }
        let agent = self.agent.clone().or_else(|| listed.chosen.clone());
        let choose = |agent: &str| match &listed.whose {
            PickerFor::NewAgent(profile) => {
                let act = NewAgentAct::Agent(agent.to_owned());
                Some(Act::NewAgent(profile.clone(), act))
            }
            PickerFor::Chat(_) => None,
        };
        let mut acts = Vec::new();
        if self.previews(listed) && !matches!(row, PickerRow::Agent(_) | PickerRow::Older) {
            acts.extend(agent.as_deref().and_then(choose));
        }
        let set = |change| listed.set(agent.as_deref(), change);
        match row {
            PickerRow::Older => {
                self.older = !self.older;
                return Vec::new();
            }
            PickerRow::Agent(id) => {
                acts.extend(choose(id));
                self.beside = None;
            }
            PickerRow::Model(value) => {
                acts.push(set(SettingChange::Model(value.clone())));
                self.model = Some(row.clone());
                self.beside = None;
            }
            PickerRow::Effort(value) => {
                let model = self.at(listed);
                let other = model.filter(|it| !it.current || self.previews(listed));
                acts.extend(other.map(|it| set(SettingChange::Model(it.value.clone()))));
                acts.push(set(SettingChange::Effort(value.clone())));
            }
            PickerRow::Permission(value) => {
                acts.push(set(SettingChange::Permission(value.clone())));
            }
            PickerRow::Mode(value) => acts.push(set(SettingChange::Mode(value.clone()))),
        }
        self.agent = None;
        acts
    }

    /// Lights a row, and with it its column.
    fn light(&mut self, row: PickerRow) {
        match &row {
            PickerRow::Agent(id) => {
                self.column = Column::Agents;
                if self.agent.as_ref() != Some(id) {
                    self.agent = Some(id.clone());
                    (self.model, self.beside) = (None, None);
                }
            }
            PickerRow::Model(_) | PickerRow::Older => {
                self.column = Column::Models;
                if self.model.as_ref() != Some(&row) {
                    (self.model, self.beside) = (Some(row), None);
                }
            }
            PickerRow::Effort(_) | PickerRow::Permission(_) | PickerRow::Mode(_) => {
                self.column = Column::Beside;
                self.beside = Some(row);
            }
        }
    }

    /// Lights what is in force of a setting, and brings it into sight.
    fn light_setting(&mut self, listed: &Listed, setting: AgentSetting) {
        let rows = self.beside(listed).into_iter();
        let rows: Vec<_> = rows.filter(|it| it.setting() == setting).collect();
        let at = rows.iter().find(|it| it.current()).or(rows.first());
        if let Some(row) = at.map(Beside::row) {
            self.light(row);
            self.moved += 1;
        }
    }

    fn step(&mut self, listed: &Listed, way: PickerWay) {
        self.moved += 1;
        let by = match way {
            PickerWay::Left => return self.across(listed, false),
            PickerWay::Right => return self.across(listed, true),
            PickerWay::Up => -1,
            PickerWay::Down => 1,
        };
        let model = |it: &ModelChoice| PickerRow::Model(it.value.clone());
        let (rows, at) = match self.column {
            Column::Agents => {
                let ids = listed.agents.iter();
                let rows = ids.map(|(id, ..)| PickerRow::Agent(id.clone())).collect();
                let at = self.agent.clone().or_else(|| listed.chosen.clone());
                (rows, at.map(PickerRow::Agent))
            }
            Column::Models => {
                let at = self.model.clone().or_else(|| self.at(listed).map(model));
                (self.model_rows(listed), at)
            }
            Column::Beside => {
                let rows = self.beside(listed).iter().map(Beside::row).collect();
                (rows, self.beside.clone().or_else(|| self.in_force(listed)))
            }
        };
        let rows: Vec<PickerRow> = rows;
        let at = at.and_then(|at| rows.iter().position(|row| *row == at));
        let last = rows.len().saturating_sub(1);
        let to = match at {
            Some(at) => at.saturating_add_signed(by).min(last),
            None if by < 0 => last,
            None => 0,
        };
        if let Some(row) = rows.into_iter().nth(to) {
            self.light(row);
        }
    }

    /// Of what is beside the models, the first that is in force.
    fn in_force(&self, listed: &Listed) -> Option<PickerRow> {
        let rows = self.beside(listed);
        rows.iter().find(|it| it.current()).map(Beside::row)
    }

    fn across(&mut self, listed: &Listed, right: bool) {
        let to = match (self.column, right) {
            (Column::Models, true) => Column::Beside,
            (Column::Agents, true) | (Column::Beside, false) => Column::Models,
            (Column::Models, false) if listed.agents.len() > 1 => Column::Agents,
            _ => return,
        };
        self.column = to;
        match to {
            Column::Agents if self.agent.is_none() => self.agent = listed.chosen.clone(),
            Column::Models if self.model.is_none() => {
                let at = self.at(listed).map(|it| PickerRow::Model(it.value.clone()));
                self.model = at.or_else(|| self.model_rows(listed).into_iter().next());
            }
            Column::Beside if self.beside.is_none() => {
                let first = || self.beside(listed).first().map(Beside::row);
                self.beside = self.in_force(listed).or_else(first);
            }
            _ => {}
        }
    }

    fn enter(&mut self, listed: &Listed) -> Vec<Act> {
        let row = match self.column {
            Column::Agents => self.agent.clone().map(PickerRow::Agent),
            Column::Models => {
                let at = || self.at(listed).map(|it| PickerRow::Model(it.value.clone()));
                let at = self.model.clone().or_else(at);
                at.filter(|at| self.model_rows(listed).contains(at))
            }
            Column::Beside => {
                let lit = self.beside.clone();
                lit.filter(|lit| self.beside(listed).iter().any(|it| it.row() == *lit))
            }
        };
        row.map_or(Vec::new(), |row| self.pick(listed, &row))
    }

    /// The first that is found is lit, for Return.
    fn typed(&mut self, listed: &Listed, edit: Edit) {
        self.words.edit(edit);
        self.column = Column::Models;
        let first = (!self.sought().is_empty())
            .then(|| self.models(listed).into_iter().next())
            .flatten();
        self.model = first.map(|it| PickerRow::Model(it.value));
        self.beside = None;
    }

    fn view(&self, listed: &Listed) -> PickerView {
        let offer = |act| Offer::Ready(DeskIntent::Picker(act));
        let pick = |row: PickerRow| match self.can(listed, &row) {
            true => offer(PickerAct::Pick(row)),
            false => Offer::Hidden,
        };
        let previews = self.previews(listed);
        let models = self.models(listed);
        let none = match &listed.settings {
            None => Some(NoModels::Loading),
            Some(settings) if settings.models.is_empty() => Some(NoModels::NoneListed),
            Some(_) if models.is_empty() && !self.sought().is_empty() => Some(NoModels::NoneFound),
            Some(_) => None,
        };
        let agents = listed
            .agents
            .iter()
            .map(|(id, name, signed_out)| PickerAgent {
                agent: id.clone(),
                name: name.clone(),
                signed_out: *signed_out,
                chosen: listed.chosen.as_ref() == Some(id),
                lit: self.agent.as_ref() == Some(id),
                pick: pick(PickerRow::Agent(id.clone())),
            });
        let models = models.into_iter().map(|choice| {
            let row = PickerRow::Model(choice.value.clone());
            PickerModel {
                chosen: choice.current && !previews,
                lit: self.model.as_ref() == Some(&row),
                pick: pick(row),
                choice,
            }
        });
        let beside = self.beside(listed).into_iter().map(|what| PickerBeside {
            chosen: what.current() && !previews,
            lit: self.beside.as_ref() == Some(&what.row()),
            pick: pick(what.row()),
            what,
        });
        PickerView {
            whose: listed.whose.clone(),
            words: self.words.given(),
            agents: match listed.agents.len() > 1 {
                true => agents.collect(),
                false => Vec::new(),
            },
            models: models.collect(),
            none,
            older: self.tucked_away(listed).map(|count| PickerOlder {
                count: count as u32,
                open: self.older,
                lit: self.model == Some(PickerRow::Older),
                turn: pick(PickerRow::Older),
            }),
            beside: beside.collect(),
            moved: self.moved,
            close: offer(PickerAct::Close),
        }
    }
}

impl Place {
    pub(crate) fn picker_view(&self, body: &Body, told: &Told) -> Option<PickerView> {
        let listed = Listed::of(self, body, told, self.picker.agent.as_deref())?;
        Some(self.picker.view(&listed))
    }

    pub(crate) fn picker_act(&mut self, body: &mut Body, act: PickerAct, cx: &mut Cx<'_>) {
        if let PickerAct::PickFrom(setting) = act {
            if let Some(profile) = self.front.clone().filter(|_| self.new_agent_shown()) {
                let open = NewAgentAct::Picking(true);
                body.act(Act::NewAgent(ByteKey(profile), open), cx);
                self.settle_picker(body, cx.told());
            }
            if let Some(listed) = Listed::of(self, body, cx.told(), None) {
                self.picker.light_setting(&listed, setting);
            }
            return;
        }
        let lit = self.picker.agent.clone();
        let Some(listed) = Listed::of(self, body, cx.told(), lit.as_deref()) else {
            return;
        };
        let picker = &mut self.picker;
        let acts = match act {
            PickerAct::Typed(edit) => {
                picker.typed(&listed, edit);
                Vec::new()
            }
            PickerAct::Point(row) => {
                picker.light(row);
                Vec::new()
            }
            PickerAct::Move(way) => {
                picker.step(&listed, way);
                Vec::new()
            }
            PickerAct::Enter => picker.enter(&listed),
            PickerAct::Pick(row) => picker.pick(&listed, &row),
            PickerAct::Close => vec![listed.close()],
            PickerAct::PickFrom(_) => Vec::new(),
        };
        for act in acts {
            body.act(act, cx);
        }
    }

    /// It starts afresh each time it opens, at what it was opened to pick.
    pub(crate) fn settle_picker(&mut self, body: &Body, told: &Told) {
        let listed = Listed::of(self, body, told, None);
        let whose = listed.as_ref().map(|it| it.whose.clone());
        if self.picker.whose == whose {
            return;
        }
        self.picker = Picker {
            whose,
            ..Picker::default()
        };
        let cards = (self.chat_shown()).and_then(|chat| body.chats.get(chat));
        let setting = cards.and_then(|at| at.card.picking());
        if let (Some(setting), Some(listed)) = (setting, &listed) {
            self.picker.light_setting(listed, setting);
        }
    }
}
