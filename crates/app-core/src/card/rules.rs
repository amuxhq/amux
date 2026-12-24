use ui_state::{Composer as Mode, InputState, SessionState};
use wire::{Input, StopJob};

use super::view::LiveWork;
use super::{AgentSetting, AskedOfAgent, Card, CardAct, Cards, NotDone, Overview, Speaking};
use crate::kit::{ChatId, Cx, Ms};
use crate::{News, SettingChange, SettingsView, act_input, setting_input};

/// How long the card's edge says in words what went live.
const SPEAKS_MS: Ms = 2_000;

impl Card {
    pub fn act(
        &mut self,
        chat: &ChatId,
        act: CardAct,
        cards: &mut Cards,
        cx: &mut Cx<'_>,
    ) -> Option<News> {
        match act {
            CardAct::Open => self.show(chat, true, cards, cx),
            CardAct::Close => self.show(chat, false, cards, cx),
            CardAct::GoneOn => self.gone_on(),
            CardAct::Fold(section) => cards.fold(chat, section, cx),
            CardAct::PickFrom(setting) if self.picking == Some(setting) => self.picking = None,
            CardAct::PickFrom(setting) => self.pick_from(setting),
            CardAct::StopPicking => self.picking = None,
            CardAct::Set(change) => self.set(chat, change, cx),
            CardAct::NextSetting => {
                let session = cx.told().session(chat);
                let next = session.and_then(|session| crate::next_setting(session.state()));
                if let Some(change) = next {
                    self.set(chat, change, cx);
                }
            }
            CardAct::PutAwayNotice => self.put_away_not_done(),
            CardAct::AskToStop(key) => {
                if can_stop(chat, &key, cx) {
                    self.stopping = Some(key);
                }
            }
            CardAct::KeepRunning => self.stopping = None,
            CardAct::Stop(key) => {
                self.stopping = None;
                if can_stop(chat, &key, cx) {
                    let session = cx.told().session(chat);
                    let stop = crate::feed::inputs::Act::StopJob(StopJob { key });
                    let stop = session.and_then(|of| act_input(of.state().kind(), stop));
                    if let Some(stop) = stop {
                        self.ask(chat, AskedOfAgent::Stop, Input::new(Vec::new(), stop), cx);
                    }
                }
            }
            CardAct::GoTo(agent) => {
                self.open = false;
                return Some(News::OpenChat(ChatId {
                    profile: chat.profile.clone(),
                    agent,
                }));
            }
        }
        None
    }

    /// Where the card is pulled in, what stands over the chat and how it is
    /// put away: a list of settings to pick from, else the card itself.
    pub fn over_chat(&self) -> Option<CardAct> {
        match (self.picking, self.open) {
            (Some(_), _) => Some(CardAct::StopPicking),
            (None, true) => Some(CardAct::Close),
            (None, false) => None,
        }
    }

    /// What was asked and not done is said no longer.
    pub fn put_away_not_done(&mut self) {
        self.not_done = None;
    }

    /// Which setting the list that is open is to pick.
    pub fn picking(&self) -> Option<AgentSetting> {
        self.picking
    }

    /// Opens the list to pick this from.
    pub fn pick_from(&mut self, setting: AgentSetting) {
        self.picking = Some(setting);
    }

    /// The person has turned to something else, and its edge says no more.
    pub fn gone_on(&mut self) {
        self.speaking = None;
    }

    fn show(&mut self, chat: &ChatId, open: bool, cards: &mut Cards, cx: &mut Cx<'_>) {
        match cards.way {
            Overview::Beside => {}
            Overview::Pane => cards.open(chat, open, cx),
            Overview::PulledIn => {
                self.open = open;
                self.speaking = None;
                if open {
                    cards.learned(cx);
                }
            }
        }
    }

    fn set(&mut self, chat: &ChatId, change: SettingChange, cx: &mut Cx<'_>) {
        self.picking = None;
        let Some(session) = cx.told().session(chat) else {
            return;
        };
        let state = session.state();
        let allowed = may_set(state, &change) || self.allows_for_pending_model(state, &change);
        if allowed && let Some(input) = setting_input(state.kind(), &change) {
            self.ask(chat, AskedOfAgent::Set(change), input, cx);
        }
    }

    /// When a person hovers another model and picks one of its efforts in one
    /// click, the model change is already in flight in `self.asked`: accept
    /// the effort if that pending model offers it.
    fn allows_for_pending_model(&self, state: &SessionState, change: &SettingChange) -> bool {
        let SettingChange::Effort(effort) = change else {
            return false;
        };
        if !runs(state) {
            return false;
        }
        let view = crate::settings(state);
        let pending_model = self.asked.iter().rev().find_map(|(asked, _)| match asked {
            AskedOfAgent::Set(SettingChange::Model(model)) => Some(model.as_str()),
            _ => None,
        });
        let Some(model) = pending_model else {
            return false;
        };
        view.models
            .iter()
            .find(|one| one.value == model)
            .is_some_and(|one| one.efforts.iter().any(|e| e == effort))
    }

    fn ask(&mut self, chat: &ChatId, asked: AskedOfAgent, mut input: Input, cx: &mut Cx<'_>) {
        self.not_done = None;
        input.input_id = cx.new_id();
        let id = cx.send(chat, input);
        self.asked.extend(id.map(|id| (asked, id)));
    }

    pub fn settle(&mut self, chat: &ChatId, open: bool, cards: &mut Cards, cx: &mut Cx<'_>) {
        self.hear(chat, cx);
        if let Some(key) = &self.stopping
            && !can_stop(chat, key, cx)
        {
            // It ended, or somebody else stopped it.
            self.stopping = None;
        }
        if cards.way == Overview::PulledIn {
            self.speak(chat, open, cards, cx);
        }
    }

    /// Hears what became of what was asked. What did not take is said, and
    /// never tried again: the person may have gone on to something else.
    fn hear(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        for (asked, id) in std::mem::take(&mut self.asked) {
            let state = cx.told().session(chat).map(|session| session.state());
            let why = match state.map(|state| state.input_state(&id)) {
                Some(Some(InputState::Sent | InputState::Queued)) => {
                    self.asked.push((asked, id));
                    continue;
                }
                Some(Some(InputState::Settled)) => None,
                Some(Some(InputState::Rejected(why))) => Some(Some(why)),
                Some(Some(InputState::Uncertain)) | None => Some(None),
                // It never went, as one before it did not take: that one is
                // what there is to say.
                Some(None) => continue,
            };
            if let Some(why) = why {
                self.not_done = Some(NotDone { asked, why });
            }
            cx.discard(chat, id);
        }
    }

    /// Says what goes live as it does, and when the person's turn comes.
    fn speak(&mut self, chat: &ChatId, open: bool, cards: &mut Cards, cx: &mut Cx<'_>) {
        let live = open.then(|| self.live_work(chat, cx.told())).flatten();
        let before = std::mem::replace(&mut self.live, live.clone());
        match live {
            None => self.speaking = None,
            Some(live) => {
                let turn_came = |before: LiveWork| live.needs_you() && !before.needs_you();
                if !self.open && before.is_none_or(turn_came) {
                    self.speaking = Some(Speaking {
                        until: cx.now + SPEAKS_MS,
                        teaches: cards.teaches(chat, cx),
                    });
                }
            }
        }
        match self.speaking {
            Some(speaking) if speaking.until <= cx.now => self.speaking = None,
            Some(speaking) => cx.wake(speaking.until),
            None => {}
        }
    }
}

/// Whether the job with this key can be stopped now: one of the agent's, or
/// the agent itself where it is one that runs inside another.
fn can_stop(chat: &ChatId, key: &str, cx: &Cx<'_>) -> bool {
    let Some(session) = cx.told().session(chat) else {
        return false;
    };
    let state = session.state();
    let jobs = crate::overview(state).jobs.into_iter();
    let mut stops = jobs.map(|job| job.stop).chain([state.native_stop()]);
    stops.any(|stop| stop.key() == Some(key))
}

/// Whether there is an agent running to be set.
pub(super) fn runs(state: &SessionState) -> bool {
    let mode = state.composer();
    !matches!(mode, Mode::Native { .. } | Mode::Resume | Mode::Ended)
}

/// Whether this pick would change anything, and is one the agent offers.
pub(super) fn may_set(state: &SessionState, change: &SettingChange) -> bool {
    runs(state) && offers(state, &crate::settings(state), change)
}

/// The same, of an agent that runs, with its settings at hand.
pub(super) fn offers(state: &SessionState, view: &SettingsView, change: &SettingChange) -> bool {
    let can = &view.changeable;
    match change {
        SettingChange::Model(value) => {
            let mut models = view.models.iter();
            can.model && models.any(|one| one.value == *value && !one.current && !one.unlisted)
        }
        SettingChange::Effort(value) => {
            let mut efforts = view.efforts.iter();
            can.effort && efforts.any(|one| one.value == *value && !one.current && !one.unlisted)
        }
        SettingChange::Permission(value) => {
            let planning = plans_in_place_of_a_permission(state, view);
            let mut all = view.permissions.iter();
            can.permission
                && all.any(|one| one.value == *value && one.settable && (!one.current || planning))
        }
        SettingChange::Mode(value) => {
            let mut modes = view.modes.iter();
            can.mode && modes.any(|one| one.value == *value && !one.current && !one.unlisted)
        }
    }
}

/// Whether the agent plans and its provider holds that and the permission in
/// one setting: then picking the permission it would go back to is what ends
/// the planning.
fn plans_in_place_of_a_permission(state: &SessionState, view: &SettingsView) -> bool {
    let mut modes = view.modes.iter();
    crate::plan_after(state).is_some()
        && modes.any(|one| one.current && one.value == wire::permissions::PLAN)
}
