//! Where the person is in the terminal, and what each key means there.
//!
//! The terminal decides entirely who has the keys. The text being edited
//! and a list being scrolled are the terminal program's own; every other key
//! comes here, and means what the place it lands in says.

use std::collections::BTreeMap;

use app_core::asks::{AnswerKey, AsksAct};
use app_core::card::{CardAct, CardView, Section};
use app_core::composer::ComposerAct;
use app_core::fleet::{AgentQuestion, FleetAct, Walk};
use app_core::kit::{ChatId, Cx, Have, Ms, ProfileId, Told};
use app_core::new_agent::{Manner, NewAgentAct};
use app_core::reports::ReportsAct;
use app_core::sandboxes::SandboxesAct;
use app_core::{Act, Body, ByteKey, ChatPane, FieldId, Offer, Page, Tool, Why};

use crate::flyover::{self, On};
use crate::frame::{Answer, ChatAt, HelpOf, Keys, Leader, Notice, Selected, Steps, ToolAt};
use crate::keys::{Code, Key};
use crate::layout::Layout;
use crate::needs::Needs;
use crate::{Go, TermConfig, TermIntent};

/// How long the leader waits before showing what can follow: typed quickly,
/// a chord never shows it.
pub(crate) const PANEL_AFTER: Ms = 400;
/// How long a second Ctrl+C has to leave amux.
const QUIT_WINDOW: Ms = 3_000;
/// How long something said in the footer stays.
const NOTICE_FOR: Ms = 5_000;
/// How long the keys must rest after a chat closed under them before home
/// takes one: as long as an agent's question waits before it takes them.
const HOLD_MS: Ms = 500;
/// The fewest columns that hold a tool beside the chat.
const TOOL_BESIDE: u16 = 100;
/// The key that opens the settings: bare on home, after the leader in a
/// chat. A comma, as a desktop app's settings sit on its command key and a
/// comma; the letters that name settings are taken.
pub const SETTINGS_KEY: char = ',';
pub const USAGE_KEY: char = 'u';
pub const REPORT_KEY: char = 'b';
/// The key that opens the page about sandboxes: the letter that, after
/// Ctrl+S, says where a new agent runs.
pub const SANDBOXES_KEY: char = 'w';
/// The key that opens the page about secrets, as a vault is what they are in:
/// `s` goes home and `k` moves up.
pub const SECRETS_KEY: char = 'v';

/// Where the person is.
#[derive(Debug)]
pub struct Place {
    /// The leader's letter: `a` makes Ctrl+A the leader.
    leader: char,
    /// The profile the client was started for, until it is in front.
    profile: Option<ProfileId>,
    /// An agent, by its id, whose chat opens once it is listed.
    open: Option<Vec<u8>>,
    pub(crate) at: At,
    /// What the person had open in each chat they were in.
    panes: BTreeMap<ChatId, Panes>,
    /// A tool takes the whole width: kept from one tool to the next while
    /// one is open.
    full: bool,
    help: Option<HelpOf>,
    leader_at: Option<Ms>,
    /// The leader's hint was clicked, so its panel shows at once.
    panel: bool,
    quit_at: Option<Ms>,
    /// When the last key was pressed since a chat closed under the person;
    /// home takes none until they stop for a moment.
    held: Option<Ms>,
    notice: Option<(Notice, Ms)>,
    /// The button a question's Enter presses.
    pub(crate) answer: Answer,
    pub(crate) ended: bool,
    freeze: u64,
    cols: u16,
    selection: Option<String>,
    layout: Layout,
    manner: Manner,
    /// Ctrl+S was pressed: the next key may name a setting.
    armed: bool,
    /// The settings flyover, and where it was opened.
    flyover: Option<(On, flyover::Open)>,
    /// The keys are on this one of the things to press over the box.
    needs: Option<usize>,
}

/// What fills the terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum At {
    Home(HomeAt),
    NewAgent,
    Chat(ChatId),
    /// A page of its own, and where it was opened from, which leaving it
    /// goes back to.
    Page(Page, Box<At>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HomeAt {
    List,
    /// The top line, where the list is searched.
    Search,
    Devices,
}

/// What stands in one chat beside its words, and which part has the keys.
#[derive(Clone, Debug, Default)]
struct Panes {
    tool: Option<Tool>,
    keys: Pane,
    /// The message waiting under the feed that the arrows moved to, by its
    /// place among them, oldest first.
    tray: Option<usize>,
    /// A review gap or comment row walked to with the keyboard.
    review_row: Option<String>,
    /// The arrows stretch what is picked in the review, rather than move.
    marking: bool,
    /// The review's search takes what is typed.
    finding: bool,
    /// Asks to stop the background job the arrows moved to in the overview.
    job: Option<Act>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Pane {
    #[default]
    Composer,
    Overview,
    Tool,
}

impl Panes {
    /// The job picked in the overview, by its place among them all: the one
    /// the arrows moved to while it can be stopped, else the first that can.
    fn job_picked(&self, card: &CardView) -> Option<usize> {
        let moved_to = stoppable(card).find(|(_, stop)| Some(*stop) == self.job.as_ref());
        Some(moved_to.or_else(|| stoppable(card).next())?.0)
    }
}

/// The background jobs in sight that can be stopped, each by its place among
/// them all and with what asks to stop it.
fn stoppable(card: &CardView) -> impl Iterator<Item = (usize, &Act)> {
    let mut sections = card.sections.iter();
    let shown = sections.any(|one| one.section == Section::Background && !one.folded);
    let jobs = card.jobs.iter().enumerate().filter(move |_| shown);
    jobs.filter_map(|(at, job)| Some((at, job.stop.ready()?)))
}

impl Place {
    pub(crate) fn new(config: TermConfig) -> Self {
        Self {
            leader: config.leader,
            profile: config.profile,
            open: config.open,
            at: At::Home(HomeAt::List),
            panes: BTreeMap::new(),
            full: false,
            help: None,
            leader_at: None,
            panel: false,
            quit_at: None,
            held: None,
            notice: None,
            answer: Answer::Yes,
            ended: false,
            freeze: 0,
            cols: TOOL_BESIDE,
            selection: None,
            layout: Layout::default(),
            manner: config.manner,
            armed: false,
            flyover: None,
            needs: None,
        }
    }

    pub(crate) fn chat(&self) -> Option<&ChatId> {
        match &self.at {
            At::Chat(chat) => Some(chat),
            _ => None,
        }
    }

    fn profile_of(body: &Body) -> Option<ProfileId> {
        body.accounts.current().cloned()
    }

    // --- getting about ------------------------------------------------------

    pub(crate) fn open(&mut self, body: &mut Body, chat: ChatId) {
        body.accounts.switch(chat.profile.clone());
        let panes = self.panes.entry(chat.clone()).or_default();
        panes.keys = Pane::Composer;
        self.at = At::Chat(chat);
        self.help = None;
        self.selection = None;
    }

    fn home(&mut self) {
        self.at = At::Home(HomeAt::List);
        self.help = None;
        self.selection = None;
    }

    /// A chat closed by itself while the person may be typing into it.
    fn closed_under(&mut self, now: Ms) {
        self.home();
        self.held = Some(now);
    }

    pub(crate) fn page(&mut self, page: Page) {
        let back = match std::mem::replace(&mut self.at, At::NewAgent) {
            At::Page(_, back) => back,
            at => Box::new(at),
        };
        self.at = At::Page(page, back);
        self.help = None;
    }

    fn leave_page(&mut self, body: &mut Body) {
        match std::mem::replace(&mut self.at, At::Home(HomeAt::List)) {
            At::Page(_, back) => match *back {
                At::Chat(chat) => self.open(body, chat),
                At::NewAgent => self.at = At::NewAgent,
                _ => self.home(),
            },
            _ => self.home(),
        }
    }

    pub(crate) fn say(&mut self, notice: Notice, now: Ms) {
        self.notice = Some((notice, now));
    }

    pub(crate) fn go(&mut self, body: &mut Body, go: Go, cx: &mut Cx<'_>) {
        self.leader_at = None;
        match go {
            Go::Home => self.home(),
            Go::NewAgent => self.at = At::NewAgent,
            Go::Page(page) => self.page(page),
            Go::Back => self.back(body, cx),
            Go::Devices => self.at = At::Home(HomeAt::Devices),
            Go::Search => self.at = At::Home(HomeAt::Search),
            Go::Help => {
                self.help = Some(match self.chat() {
                    Some(_) => HelpOf::Chat,
                    None => HelpOf::Home,
                })
            }
            Go::LeaderPanel => {
                self.leader_at = Some(cx.now);
                self.panel = true;
            }
            Go::Overview => self.overview(body, cx),
            Go::Composer => self.give(Pane::Composer),
            Go::Tool(tool) => self.tool(tool),
            Go::ToolSize => self.full = !self.full,
            Go::FindInReview => self.find_in_review(),
            Go::CloseTool => self.close_tool(),
            Go::Leave => self.ended = true,
            Go::Setting(setting) => {
                if let Some(on) = self.on(body) {
                    let open = flyover::open_setting(&on, &self.manner, body, setting, cx);
                    self.flyover = open.map(|open| (on, open));
                }
            }
            Go::CopyOnSelect(on) => {
                self.layout.copy_on_select = on;
                self.layout.keep(cx);
            }
        }
    }

    fn panes(&mut self) -> Option<&mut Panes> {
        let chat = self.chat()?.clone();
        self.panes.get_mut(&chat)
    }

    fn give(&mut self, pane: Pane) {
        if let Some(panes) = self.panes() {
            panes.keys = pane;
        }
    }

    /// Opens the overview with the keys; gives it the keys; shuts it.
    /// The card keeps whether each chat's overview is open, here and in the
    /// next run; a tool open in its place hides it without shutting it.
    fn overview(&mut self, body: &mut Body, cx: &mut Cx<'_>) {
        let Some(chat) = self.chat().cloned() else {
            return;
        };
        let open = body.card_open(&chat);
        let panes = self.panes.entry(chat.clone()).or_default();
        let card = |act| Act::Card(chat.clone(), act);
        if panes.tool.take().is_some() || !open {
            panes.keys = Pane::Overview;
            if !open {
                body.act(card(CardAct::Open), cx);
            }
        } else if panes.keys != Pane::Overview {
            panes.keys = Pane::Overview;
        } else {
            panes.keys = Pane::Composer;
            body.act(card(CardAct::Close), cx);
        }
    }

    fn tool(&mut self, tool: Tool) {
        // The review is read across the whole width, with its list of files
        // beside it.
        let review = tool == Tool::Review;
        let Some(panes) = self.panes() else {
            return;
        };
        panes.tool = Some(tool);
        panes.keys = Pane::Tool;
        self.full |= review;
    }

    /// A tool the core opens for a chat shows only while that chat is the
    /// one on screen; elsewhere the person has gone on.
    pub(crate) fn tool_in(&mut self, chat: &ChatId, tool: Tool) {
        if self.chat() == Some(chat) {
            self.tool(tool);
        }
    }

    pub(crate) fn tool_gone(&mut self, chat: &ChatId, tool: &Tool) {
        let shown = self.panes.get(chat).and_then(|panes| panes.tool.as_ref());
        if self.chat() == Some(chat) && shown == Some(tool) {
            self.close_tool();
        }
    }

    fn find_in_review(&mut self) {
        let Some(panes) = self.panes() else {
            return;
        };
        if panes.tool != Some(Tool::Review) {
            return;
        }
        panes.keys = Pane::Tool;
        panes.finding = true;
        panes.marking = false;
        self.full = true;
    }

    fn close_tool(&mut self) {
        let Some(panes) = self.panes() else {
            return;
        };
        panes.tool = None;
        panes.keys = Pane::Composer;
        panes.review_row = None;
        panes.marking = false;
        panes.finding = false;
        self.full = false;
    }

    /// Esc: one thing closes, or one step back.
    fn back(&mut self, body: &mut Body, cx: &mut Cx<'_>) {
        if self.help.take().is_some() {
            return;
        }
        match self.at.clone() {
            At::Page(..) => self.leave_page(body),
            At::NewAgent => self.home(),
            At::Home(HomeAt::Search) => {
                self.at = At::Home(HomeAt::List);
                if let Some(profile) = Self::profile_of(body) {
                    body.act(Act::Fleet(profile.into(), FleetAct::ShowAll), cx);
                }
            }
            At::Home(HomeAt::Devices) => self.at = At::Home(HomeAt::List),
            At::Home(HomeAt::List) => {
                if let Some(profile) = Self::profile_of(body) {
                    body.act(Act::Fleet(profile.into(), FleetAct::ShowAll), cx);
                }
            }
            At::Chat(_) => {
                let full = self.full;
                let Some(panes) = self.panes() else {
                    return;
                };
                match (panes.tool.is_some(), panes.keys) {
                    (true, _) if full => self.full = false,
                    (true, _) => self.close_tool(),
                    (false, Pane::Overview) => panes.keys = Pane::Composer,
                    _ => {}
                }
            }
        }
    }

    // --- keys ---------------------------------------------------------------

    pub(crate) fn key(&mut self, body: &mut Body, key: Key, cx: &mut Cx<'_>) {
        let now = cx.now;
        // The settings key waits for this key only.
        let armed = std::mem::take(&mut self.armed);
        // Ctrl+C reaches here only with nothing to clear.
        if key == Key::ctrl('c') {
            self.leader_at = None;
            self.panel = false;
            match self.quit_at.take() {
                Some(at) if now < at + QUIT_WINDOW => self.ended = true,
                _ => self.quit_at = Some(now),
            }
            return;
        }
        self.quit_at = None;
        if let Some(view) = body.reports.view(body.accounts.current()) {
            if key.is(Code::Esc) {
                match view {
                    app_core::reports::ReportView::Open(open) => match open.question {
                        Some(question) => press(body, &question.no, cx),
                        None => body.act(Act::Reports(ReportsAct::Close), cx),
                    },
                    app_core::reports::ReportView::Offered { no, .. } => press(body, &no, cx),
                }
            }
            return;
        }
        if self.help.is_some() {
            if !matches!(
                key.code,
                Code::Up | Code::Down | Code::PageUp | Code::PageDown
            ) {
                self.help = None;
            }
            return;
        }
        if self.setting_up(body) {
            self.setup_key(body, key, cx);
            return;
        }
        // Something asked about sandboxes has them too, over wherever the
        // person is, and what is asked about secrets over theirs.
        if let Some(put_away) = self.put_away(body, cx.told()) {
            if key.is(Code::Esc) {
                press(body, &put_away, cx);
            }
            return;
        }
        // Settings and usage have every key but Ctrl+C: they are screens of
        // their own, with no chat under them.
        if let At::Page(..) = self.at {
            if key.is(Code::Esc) && Self::leaves_over_sandboxes(body, cx) {
                return;
            }
            if key.is(Code::Esc) {
                self.leave_page(body);
            }
            return;
        }
        if key == Key::ctrl(self.leader) {
            self.leader_at = Some(now);
            self.panel = false;
            return;
        }
        if self.leader_at.take().is_some() {
            self.panel = false;
            self.chord(body, key, cx);
            return;
        }
        if self.holding(now) {
            self.held = Some(now);
            return;
        }
        self.selected_key(body, key, armed, cx);
    }

    fn holding(&self, now: Ms) -> bool {
        self.held.is_some_and(|at| now < at + HOLD_MS)
    }

    /// Setting up has taken the window: it runs over home, which is where
    /// it opens, and only there.
    fn setting_up(&self, body: &Body) -> bool {
        let Some(profile) = body.accounts.current() else {
            return false;
        };
        let running = body
            .profiles
            .get(profile)
            .is_some_and(|at| at.setup.running());
        running && matches!(self.at, At::Home(_))
    }

    /// Esc puts a step off, after calling off a sign-in it started; a step
    /// that cannot be put off goes on instead. Enter goes on.
    fn setup_key(&mut self, body: &mut Body, key: Key, cx: &mut Cx<'_>) {
        let Some(profile) = body.accounts.current().cloned() else {
            return;
        };
        let beside = app_core::setup::Beside::default();
        let Some(view) = body
            .profiles
            .get(&profile)
            .map(|at| at.setup.view(&profile, cx.told(), beside))
        else {
            return;
        };
        let Some(step) = view.step else {
            return;
        };
        // The daemon holds the account here, as `Term::holder` says.
        let around = body
            .accounts
            .around(app_core::accounts::Holder::Daemon, cx.told());
        let signing_in = around.and_then(|around| around.signing_in);
        match key.code {
            Code::Esc
                if signing_in
                    .as_ref()
                    .is_some_and(|one| one.cancel.ready().is_some()) =>
            {
                let cancel = signing_in.map(|one| one.cancel).unwrap_or(Offer::Hidden);
                press(body, &cancel, cx);
            }
            Code::Esc => match step.later.ready() {
                Some(_) => press(body, &step.later, cx),
                None => press(body, &step.next, cx),
            },
            Code::Enter if !key.ctrl && !key.alt => press(body, &step.next, cx),
            _ => {}
        }
    }

    /// What putting away does that is asked about sandboxes, or over the page
    /// about secrets.
    fn put_away(&self, body: &Body, told: &Told) -> Option<Offer> {
        let profile = body.accounts.current()?;
        let at = body.profiles.get(profile)?;
        if let At::Page(Page::Secrets, _) = self.at
            && let Some(sheet) = at.secrets.page(profile, told).sheet
        {
            return Some(sheet.put_away.act);
        }
        let sheet = at.sandboxes.around(profile, told).sheet?;
        Some(sheet.put_away.act)
    }

    /// Goes back from a page over the one about sandboxes, where one is open.
    fn leaves_over_sandboxes(body: &mut Body, cx: &mut Cx<'_>) -> bool {
        let Some(profile) = body.accounts.current().cloned() else {
            return false;
        };
        let at = body.profiles.get(&profile);
        let is_open = at.is_some_and(|at| at.sandboxes.is_over());
        if is_open {
            let close = SandboxesAct::Back;
            body.act(Act::Sandboxes(ByteKey(profile), close), cx);
        }
        is_open
    }

    /// The daemon runs sandboxes, so there is a page about them.
    fn has_sandboxes(body: &Body, told: &Told) -> bool {
        let profile = body.accounts.current();
        profile.is_some_and(|profile| app_core::sandboxes::offered(profile, told))
    }

    fn has_secrets(body: &Body, told: &Told) -> bool {
        let profile = body.accounts.current();
        profile.is_some_and(|profile| app_core::secrets::offered(profile, told))
    }

    /// What stands over the box or the list, and which of it has the keys.
    fn needs(&self, body: &Body, told: &Told) -> Needs {
        let Some(profile) = body.accounts.current() else {
            return Needs::default();
        };
        let mut needs = match &self.at {
            At::NewAgent => {
                let page = flyover::new_agent_view(body, profile, &self.manner, told);
                page.map(|page| Needs::of_new_agent(&page))
                    .unwrap_or_default()
            }
            At::Chat(chat) => {
                let pane = body.pane(chat, told);
                pane.as_ref().map(Needs::of_chat).unwrap_or_default()
            }
            At::Home(_) => Needs::of_notice(body.notices(told).first()),
            At::Page(..) => Needs::default(),
        };
        let last = needs.presses().len().checked_sub(1);
        needs.on = self.needs.zip(last).map(|(on, last)| on.min(last));
        needs
    }

    /// A key while the things to press over the box have them. Past the last
    /// one Tab goes on to what is next, as from the message.
    fn needs_key(&mut self, body: &mut Body, needs: &Needs, key: Key, cx: &mut Cx<'_>) {
        let on = needs.on.unwrap_or(0);
        let presses = needs.presses();
        match key.code {
            Code::Esc => self.needs = None,
            Code::Up | Code::Left | Code::BackTab => self.needs = on.checked_sub(1),
            Code::Down | Code::Right => self.needs = Some((on + 1).min(presses.len() - 1)),
            Code::Tab if on + 1 < presses.len() => self.needs = Some(on + 1),
            Code::Tab => {
                self.needs = None;
                if self.panes().is_some_and(|panes| panes.tool.is_some()) {
                    self.give(Pane::Tool);
                }
            }
            Code::Enter | Code::Char(' ') if !key.ctrl && !key.alt => {
                let act = presses[on].clone();
                // A file ticked leaves the keys where they are, for the next.
                let rows = needs.card.iter().flat_map(|card| &card.rows);
                let files = rows.flat_map(|row| &row.files);
                let mut ticks = files.flat_map(|files| &files.ticks);
                if !ticks.any(|file| file.turn.ready() == Some(&act)) {
                    self.needs = None;
                }
                body.act(act, cx);
            }
            _ => {}
        }
    }

    fn reporting(body: &Body) -> bool {
        body.reports.view(body.accounts.current()).is_some()
    }

    /// A key after the leader.
    fn chord(&mut self, body: &mut Body, key: Key, cx: &mut Cx<'_>) {
        if key.bare() == Some(REPORT_KEY) {
            self.freeze += 1;
            return;
        }
        let Some(chat) = self.chat().cloned() else {
            return;
        };
        // Ctrl held through the leader is taken as the bare letter only
        // where an interrupt cannot become something else.
        let letter = match key.letter() {
            Some('o') if key.ctrl => 'o',
            Some(_) if key.ctrl => return,
            Some(letter) => letter,
            None => return,
        };
        match letter {
            '?' => self.help = Some(HelpOf::Chat),
            's' => self.home(),
            'h' => self.at = At::Home(HomeAt::Devices),
            SETTINGS_KEY => self.page(Page::Settings),
            USAGE_KEY => self.page(Page::Usage),
            SANDBOXES_KEY if Self::has_sandboxes(body, cx.told()) => self.page(Page::Sandboxes),
            SECRETS_KEY if Self::has_secrets(body, cx.told()) => self.page(Page::Secrets),
            'd' => self.ended = true,
            'o' => self.overview(body, cx),
            'n' => {
                let profile = chat.profile.clone().into();
                body.act(Act::NewAgent(profile, NewAgentAct::Like(chat.agent)), cx);
                self.at = At::NewAgent;
            }
            'f' => self.tool(Tool::Files),
            'r' => self.tool(Tool::Review),
            'x' => self.settle_chat(body, chat, cx),
            _ => {}
        }
    }

    /// Home, settling the chat's agent there. One already settled stays in
    /// its chat: on home `x` would offer to delete it, which is not what
    /// settling asked for.
    fn settle_chat(&mut self, body: &mut Body, chat: ChatId, cx: &mut Cx<'_>) {
        let Some(pane) = body.pane(&chat, cx.told()) else {
            return;
        };
        let settle = pane.agent.menu.as_ref().map(|menu| menu.settle.clone());
        let Some(Offer::Ready(act)) = settle else {
            self.say(Notice::AlreadySettled, cx.now);
            return;
        };
        self.home();
        body.act(act, cx);
    }

    /// A key for whatever has the keys.
    fn selected_key(&mut self, body: &mut Body, key: Key, armed: bool, cx: &mut Cx<'_>) {
        if let Some(question) = Self::question(body, cx.told()) {
            self.question_key(body, question, key, cx);
            return;
        }
        if let Some(on) = self.on(body) {
            if let Some((at, open)) = &self.flyover
                && *at == on
            {
                let mut slot = Some(open.clone());
                flyover::key(&mut slot, &on, &self.manner, body, key, cx);
                self.flyover = slot.map(|open| (on, open));
                return;
            }
            if armed {
                match flyover::open(&on, &self.manner, body, key, cx) {
                    Some(open) => {
                        self.flyover = open.map(|open| (on, open));
                        return;
                    }
                    // Esc takes the settings key back; any other key was
                    // never meant for it and does its own job.
                    None if key.is(Code::Esc) => return,
                    None => {}
                }
            }
        }
        let needs = self.needs(body, cx.told());
        if needs.on.is_some() {
            self.needs_key(body, &needs, key, cx);
            return;
        }
        match self.at.clone() {
            At::Home(HomeAt::List) => self.home_key(body, key, cx),
            At::Home(HomeAt::Search) => self.search_key(body, key, cx),
            At::Home(HomeAt::Devices) => {
                if key.is(Code::Esc)
                    && let Some(profile) = Self::profile_of(body)
                    && body
                        .profiles
                        .get(&profile)
                        .is_some_and(|at| at.devices.choosing())
                {
                    body.act(
                        Act::Devices(profile.into(), app_core::devices::DevicesAct::CancelAdd),
                        cx,
                    );
                } else if key.is(Code::Esc) || key.bare() == Some('q') {
                    self.at = At::Home(HomeAt::List);
                }
            }
            At::NewAgent => self.new_agent_key(body, key, cx),
            At::Chat(chat) => self.chat_key(body, chat, key, cx),
            At::Page(..) => {}
        }
    }

    /// The waiting message picked in the chat on screen, while there is one
    /// at that place.
    fn tray(&self, body: &Body, told: &Told) -> Option<usize> {
        let chat = self.chat()?;
        let at = self.panes.get(chat)?.tray?;
        let pane = body.pane(chat, told)?;
        let last = waiting(&pane.composer).len().checked_sub(1)?;
        Some(at.min(last))
    }

    /// Where a settings flyover would open now.
    fn on(&self, body: &Body) -> Option<On> {
        match &self.at {
            At::NewAgent => Self::profile_of(body).map(On::NewAgent),
            At::Chat(chat) => Some(On::Chat(chat.clone())),
            _ => None,
        }
    }

    /// The flyover open here, if any.
    fn flyover_here(&self, body: &Body, told: &Told) -> Option<flyover::Flyover> {
        let (on, open) = self.flyover.as_ref()?;
        if self.on(body).as_ref() != Some(on) {
            return None;
        }
        flyover::view(on, open, body, &self.manner, told)
    }

    fn question(body: &Body, told: &Told) -> Option<AgentQuestion> {
        let profile = body.accounts.current()?;
        let fleet = &body.profiles.get(profile)?.fleet;
        fleet.around(profile, None, told).question
    }

    /// A question asked before something is done takes only its own keys,
    /// so a sentence typed by mistake ends nothing.
    fn question_key(
        &mut self,
        body: &mut Body,
        question: AgentQuestion,
        key: Key,
        cx: &mut Cx<'_>,
    ) {
        let (yes, no) = match &question {
            AgentQuestion::Settle { settle, cancel, .. } => (settle, cancel),
            AgentQuestion::Delete { delete, cancel, .. } => (delete, cancel),
            AgentQuestion::Rename { rename, cancel, .. } => {
                match key.code {
                    Code::Enter => press(body, rename, cx),
                    Code::Esc => press(body, cancel, cx),
                    _ => {}
                }
                return;
            }
        };
        let press_now = |place: &mut Self, body: &mut Body, offer: &Offer, cx: &mut Cx<'_>| {
            place.answer = Answer::Yes;
            press(body, offer, cx);
        };
        match key.code {
            Code::Enter if !key.ctrl && !key.alt => match self.answer {
                Answer::Yes => press_now(self, body, yes, cx),
                Answer::No => press_now(self, body, no, cx),
            },
            Code::Esc => press_now(self, body, no, cx),
            Code::Left | Code::Right | Code::Up | Code::Down | Code::Tab | Code::BackTab => {
                self.answer = match self.answer {
                    Answer::Yes => Answer::No,
                    Answer::No => Answer::Yes,
                }
            }
            _ => {}
        }
    }

    fn home_key(&mut self, body: &mut Body, key: Key, cx: &mut Cx<'_>) {
        let Some(profile) = Self::profile_of(body) else {
            return;
        };
        let fleet = |act| Act::Fleet(profile.clone().into(), act);
        // Only home's own keys act: Control with a letter is never taken as
        // the bare letter, so an interrupt meant for a chat settles nothing.
        if key.ctrl || key.alt {
            return;
        }
        let rows = (body.profiles.get(&profile)).map(|at| {
            (
                at.fleet.rows(&profile, cx.told()),
                at.fleet.view(&profile, cx.told()),
            )
        });
        let Some((rows, list)) = rows else {
            return;
        };
        let lit = list.highlighted.as_ref();
        let row = lit.and_then(|agent| rows.iter().find(|row| row.row.card.agent == *agent));
        match key.code {
            Code::Char('q') => self.ended = true,
            Code::Char('?') => self.help = Some(HelpOf::Home),
            Code::Char(REPORT_KEY) => self.freeze += 1,
            Code::Up | Code::Char('k') => body.act(fleet(FleetAct::Walk(Walk::Up)), cx),
            Code::Down | Code::Char('j') => body.act(fleet(FleetAct::Walk(Walk::Down)), cx),
            Code::Home | Code::Char('g') => {
                let first = rows.first().map(|row| row.row.card.agent.clone());
                body.act(fleet(FleetAct::Highlight(first)), cx);
            }
            Code::End | Code::Char('G') => {
                let last = rows.last().map(|row| row.row.card.agent.clone());
                body.act(fleet(FleetAct::Highlight(last)), cx);
            }
            Code::Enter => match row {
                Some(row) => press(body, &row.menu.open, cx),
                None => press(body, &list.open_first, cx),
            },
            Code::Char('/') => self.at = At::Home(HomeAt::Search),
            Code::Esc => press(body, &list.show_all, cx),
            Code::Char('n') => self.at = At::NewAgent,
            Code::Char('h') => self.at = At::Home(HomeAt::Devices),
            Code::Char(SETTINGS_KEY) => self.page(Page::Settings),
            Code::Char(USAGE_KEY) => self.page(Page::Usage),
            Code::Char(SANDBOXES_KEY) if Self::has_sandboxes(body, cx.told()) => {
                self.page(Page::Sandboxes);
            }
            Code::Char(SECRETS_KEY) if Self::has_secrets(body, cx.told()) => {
                self.page(Page::Secrets);
            }
            Code::Tab if !self.needs(body, cx.told()).presses().is_empty() => {
                self.needs = Some(0);
            }
            Code::Char('r') => {
                if let Some(row) = row {
                    press(body, &row.menu.rename, cx);
                }
            }
            Code::Char('x') => {
                if let Some(row) = row {
                    let menu = &row.menu;
                    let first = [&menu.cancel_settle, &menu.settle, &menu.delete]
                        .into_iter()
                        .find(|offer| matches!(offer, Offer::Ready(_)));
                    if let Some(offer) = first {
                        press(body, offer, cx);
                    }
                }
            }
            Code::Char('p') => {
                if let Some(row) = row {
                    let pin = match &row.menu.pin {
                        Offer::Ready(_) => &row.menu.pin,
                        _ => &row.menu.unpin,
                    };
                    press(body, pin, cx);
                }
            }
            _ => {}
        }
    }

    fn search_key(&mut self, body: &mut Body, key: Key, cx: &mut Cx<'_>) {
        let Some(profile) = Self::profile_of(body) else {
            return;
        };
        let fleet = |act| Act::Fleet(profile.clone().into(), act);
        match key.code {
            Code::Esc => {
                self.at = At::Home(HomeAt::List);
                body.act(fleet(FleetAct::ShowAll), cx);
            }
            Code::Enter => self.at = At::Home(HomeAt::List),
            Code::Up => body.act(fleet(FleetAct::Walk(Walk::Up)), cx),
            Code::Down => body.act(fleet(FleetAct::Walk(Walk::Down)), cx),
            _ => {}
        }
    }

    fn new_agent_key(&mut self, body: &mut Body, key: Key, cx: &mut Cx<'_>) {
        let Some(profile) = Self::profile_of(body) else {
            return;
        };
        match key.code {
            Code::Char('s') if key.ctrl && !key.alt => self.armed = true,
            Code::Esc => self.home(),
            Code::Tab if !self.needs(body, cx.told()).presses().is_empty() => {
                self.needs = Some(0);
            }
            // Shift+Tab steps the permission, and plan among them, as in a
            // chat.
            Code::BackTab => {
                let page = flyover::new_agent_view(body, &profile, &self.manner, cx.told());
                if let Some(page) = page {
                    press(body, &page.step, cx);
                }
            }
            Code::Enter if !key.ctrl && !key.alt => {
                let page = (body.profiles.get(&profile)).map(|at| {
                    at.new_agent
                        .view(&profile, &self.manner, &at.sandboxes, cx.told())
                });
                let Some(page) = page else {
                    return;
                };
                // Where it cannot start until something over the box is
                // done, that takes the keys rather than being done unseen.
                if let Offer::Disabled(Why::NoProvider | Why::ProviderInTrouble | Why::NotConfirmed) =
                    page.enter
                    && !Needs::of_new_agent(&page).presses().is_empty()
                {
                    self.needs = Some(0);
                    return;
                }
                press(body, &page.enter, cx);
            }
            _ => {}
        }
    }

    fn chat_key(&mut self, body: &mut Body, chat: ChatId, key: Key, cx: &mut Cx<'_>) {
        let Some(pane) = body.pane(&chat, cx.told()) else {
            return;
        };
        if key == Key::ctrl('o') {
            self.overview(body, cx);
            return;
        }
        // Stopping is always there, whatever stands over the chat.
        if key == Key::ctrl('x') {
            press(body, &pane.composer.stop, cx);
            return;
        }
        // Asked whether to stop: Enter stops, Esc keeps it running.
        if let Some(asked) = pane.card.as_ref().and_then(|card| card.stopping.as_ref()) {
            match key.code {
                Code::Enter => press(body, &asked.stop, cx),
                Code::Esc => press(body, &asked.keep, cx),
                _ => {}
            }
            return;
        }
        let panes = self.panes.entry(chat.clone()).or_default().clone();
        match (panes.tool, panes.keys) {
            (Some(tool), Pane::Tool) => {
                // Tab hands the keys to the message, the tool left open.
                if key.is(Code::Tab) {
                    self.give(Pane::Composer);
                    return;
                }
                if tool == Tool::Review && panes.finding {
                    // What is typed is the search's; Esc goes back to the
                    // diff, Enter to the first thing found.
                    match key.code {
                        Code::Esc => {}
                        Code::Enter => crate::review::first_found(body, &chat, cx),
                        _ => return,
                    }
                    if let Some(panes) = self.panes.get_mut(&chat) {
                        panes.finding = false;
                    }
                    return;
                }
                if tool == Tool::Review && key.bare() == Some('/') {
                    return self.find_in_review();
                }
                if tool == Tool::Review {
                    let mut focus = panes.review_row;
                    let mut marking = panes.marking;
                    let handled =
                        crate::review::key(body, &chat, &mut focus, &mut marking, key, cx);
                    let panes = self.panes.entry(chat.clone()).or_default();
                    panes.review_row = focus;
                    panes.marking = marking;
                    if handled {
                        return;
                    }
                }
                if self.files_key(body, &chat, &tool, key, cx) {
                    return;
                }
                return self.tool_key(key);
            }
            (_, Pane::Overview) => {
                if key.is(Code::Esc) || key.bare() == Some('q') {
                    self.give(Pane::Composer);
                } else if let Some(card) = &pane.card {
                    self.job_key(body, &chat, card, key, cx);
                }
                return;
            }
            _ => {}
        }
        if let Some(asks) = &pane.asks {
            let ask = asks.card.key.clone();
            if !asks.takes_keys {
                let picks = !pane.composer.commands.is_empty();
                if key.is(Code::Tab) && !picks {
                    body.act(Act::Asks(chat, AsksAct::TurnTo { ask }), cx);
                    return;
                }
                // With words in the message its keys go on being its own.
                if !pane.composer.has_message() {
                    body.act(Act::Asks(chat, AsksAct::KeyPressed), cx);
                    return;
                }
            } else {
                match key.code {
                    Code::Enter => {
                        let key = AnswerKey::Return;
                        body.act(Act::Asks(chat, AsksAct::Key { ask, key }), cx);
                    }
                    // It goes back a step of the ask, or in the chat, and
                    // never answers.
                    Code::Esc if asks.back.ready().is_some() => press(body, &asks.back, cx),
                    Code::Esc => self.back(body, cx),
                    _ => {}
                }
                return;
            }
        }
        if let Some(at) = panes.tray {
            self.tray_key(body, &chat, &pane, at, key, cx);
            return;
        }
        self.composer_key(body, &chat, &pane, key, cx);
    }

    /// A key on the overview's background jobs: the arrows move among those
    /// that can be stopped, and `x` asks whether to stop the one picked.
    fn job_key(
        &mut self,
        body: &mut Body,
        chat: &ChatId,
        card: &CardView,
        key: Key,
        cx: &mut Cx<'_>,
    ) {
        let panes = self.panes.entry(chat.clone()).or_default();
        let jobs: Vec<_> = stoppable(card).collect();
        let Some(at) = jobs
            .iter()
            .position(|(job, _)| Some(*job) == panes.job_picked(card))
        else {
            return;
        };
        let to = match key.code {
            Code::Up => at.saturating_sub(1),
            Code::Down => at + 1,
            _ => match key.bare() {
                Some('k') => at.saturating_sub(1),
                Some('j') => at + 1,
                Some('x') => return body.act(jobs[at].1.clone(), cx),
                _ => return,
            },
        };
        panes.job = jobs
            .get(to)
            .or(jobs.last())
            .map(|(_, stop)| (*stop).clone());
    }

    /// A key while a waiting message is picked: the arrows move among them,
    /// Enter sends it now (or again), Backspace takes it back (or gives it
    /// up), and Esc or Down past the newest goes back to the message.
    fn tray_key(
        &mut self,
        body: &mut Body,
        chat: &ChatId,
        pane: &ChatPane,
        at: usize,
        key: Key,
        cx: &mut Cx<'_>,
    ) {
        let entries = waiting(&pane.composer);
        let panes = self.panes.entry(chat.clone()).or_default();
        let Some(last) = entries.len().checked_sub(1) else {
            panes.tray = None;
            return;
        };
        let at = at.min(last);
        let (first, second) = &entries[at];
        let offer = match key.code {
            Code::Esc => None,
            Code::Up => {
                panes.tray = Some(at.saturating_sub(1));
                return;
            }
            Code::Down if at < last => {
                panes.tray = Some(at + 1);
                return;
            }
            Code::Down => None,
            Code::Enter if !key.ctrl && !key.alt => Some(first),
            Code::Backspace | Code::Delete => Some(second),
            _ => return,
        };
        // Acting on one hands the keys back to the message: a withdrawn
        // one's words are there to edit, and a second Enter must not act
        // on the next.
        panes.tray = None;
        if let Some(offer) = offer {
            press(body, offer, cx);
        }
    }

    fn files_pane(
        body: &Body,
        chat: &ChatId,
        tool: &Tool,
        told: &Told,
    ) -> Option<app_core::files::FilesPane> {
        let at = body.chats.get(chat)?;
        let tools = std::collections::BTreeSet::from([tool.clone()]);
        let around = app_core::files::AroundFiles {
            takes_words: body
                .pane(chat, told)
                .is_some_and(|pane| pane.composer.field.is_some()),
            of_another: told
                .session(chat)
                .is_some_and(|session| session.state().native()),
        };
        let of = app_core::files::FilesOf::Agent(chat.clone());
        at.files.pane(&of, &tools, around, told)
    }

    fn files_key(
        &mut self,
        body: &mut Body,
        chat: &ChatId,
        tool: &Tool,
        key: Key,
        cx: &mut Cx<'_>,
    ) -> bool {
        use app_core::files::{FileAct, FileFind, FilesAct, FilesOf, FindAct, Finder, Listing};
        if key.ctrl || key.alt {
            return false;
        }
        let of = FilesOf::Agent(chat.clone());
        let Some(files) = Self::files_pane(body, chat, tool, cx.told()) else {
            return false;
        };
        match tool {
            Tool::Files | Tool::Folder(_) => {
                let listing = match tool {
                    Tool::Folder(path) => Listing::Folder(path.clone()),
                    _ => Listing::Tree,
                };
                let finder = Finder::In(listing);
                let searching = files.finds.iter().any(|find| find.at == finder);
                if searching {
                    if key.is(Code::Esc) {
                        body.act(Act::Files(of, FilesAct::Find(finder, FindAct::Close)), cx);
                    }
                    return true;
                }
                match key.code {
                    Code::Char('/') => {
                        body.act(Act::Files(of, FilesAct::Find(finder, FindAct::Open)), cx);
                        true
                    }
                    Code::Char('r') => {
                        body.act(Act::Files(of, FilesAct::Refresh), cx);
                        true
                    }
                    _ => false,
                }
            }
            Tool::File(id) => {
                let Some(open) = files.open.iter().find(|file| file.id == *id) else {
                    return false;
                };
                if open.search.is_some() {
                    if key.is(Code::Esc) {
                        body.act(
                            Act::Files(of, FilesAct::File(*id, FileAct::Find(FileFind::Close))),
                            cx,
                        );
                    }
                    return true;
                }
                match key.code {
                    Code::Char('/') => {
                        press(body, &open.find, cx);
                        true
                    }
                    Code::Char('a') => pressed(body, &open.refer, cx),
                    Code::Char('d') => pressed(body, &open.show_change, cx),
                    Code::Char('c') => pressed(body, &open.copy, cx),
                    Code::Char('e') => pressed(body, &open.edit, cx),
                    Code::Char('o') => pressed(body, &open.reveal, cx),
                    Code::Char('m') => pressed(body, &open.turn, cx),
                    Code::Char('r') => pressed(body, &open.again, cx),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn tool_key(&mut self, key: Key) {
        match key.code {
            Code::Esc if !key.ctrl => {
                if self.full {
                    self.full = false;
                } else {
                    self.close_tool();
                }
            }
            Code::Char('q') if !key.ctrl && !key.alt => self.close_tool(),
            Code::Char('f') if !key.ctrl && !key.alt => self.full = !self.full,
            _ => {}
        }
    }

    fn composer_key(
        &mut self,
        body: &mut Body,
        chat: &ChatId,
        pane: &ChatPane,
        key: Key,
        cx: &mut Cx<'_>,
    ) {
        let composer = &pane.composer;
        if !composer.commands.is_empty() && !key.ctrl && !key.alt {
            match key.code {
                Code::Up => {
                    press(body, &composer.keys.up, cx);
                    self.selection = None;
                    return;
                }
                Code::Down => {
                    press(body, &composer.keys.down, cx);
                    self.selection = None;
                    return;
                }
                Code::Tab => {
                    press(body, &composer.keys.tab, cx);
                    self.selection = None;
                    return;
                }
                Code::Enter => {
                    press(body, &composer.keys.enter, cx);
                    self.selection = None;
                    return;
                }
                _ => {}
            }
        }
        match key.code {
            Code::Char('s') if key.ctrl && !key.alt => self.armed = true,
            Code::Enter if !key.ctrl && !key.alt => {
                press(body, &composer.send_once_attached, cx);
            }
            // Up from an empty message reaches the newest message waiting
            // under the feed, and with none waiting, the last one sent.
            Code::Up if composer.blank && !waiting(composer).is_empty() => {
                let newest = waiting(composer).len() - 1;
                self.panes.entry(chat.clone()).or_default().tray = Some(newest);
            }
            Code::Up if composer.blank => press(body, &composer.recall, cx),
            // Shift+Tab steps the agent's permission, and plan among them,
            // as its own Shift+Tab does.
            Code::BackTab => {
                if let Some(card) = &pane.card {
                    press(body, &card.runs_on.next, cx);
                }
            }
            Code::Tab if !Needs::of_chat(pane).presses().is_empty() => {
                self.needs = Some(0);
            }
            // Tab hands the keys to the tool open beside the message.
            Code::Tab if !key.ctrl && !key.alt => {
                if self
                    .panes
                    .get(chat)
                    .is_some_and(|panes| panes.tool.is_some())
                {
                    self.give(Pane::Tool);
                }
            }
            Code::Esc => self.back(body, cx),
            Code::Char('r') if self.selection.is_some() && !key.ctrl && !key.alt => {
                let words = self.selection.take().unwrap_or_default();
                let quote = app_core::message::MessageAct::Quote { words, at: None };
                let act = Act::Composer(chat.clone(), ComposerAct::Write(quote));
                if composer.field.is_some() {
                    body.act(act, cx);
                }
            }
            _ => {}
        }
        // Any other key lets a selection go.
        self.selection = None;
    }

    pub(crate) fn paste(&mut self) {
        // A paste calls off a leader left waiting, so the next letter typed
        // is never taken as a command.
        self.leader_at = None;
        self.panel = false;
        self.armed = false;
    }

    pub(crate) fn act(&mut self, body: &mut Body, act: Act, cx: &mut Cx<'_>) {
        // Passive viewport reports come from drawing rather than a person's
        // click or key, so they must not cancel an armed leader chord, quit
        // window, tray selection or flyover.
        let passive = matches!(
            act,
            Act::Feed(
                _,
                app_core::feed::FeedAct::Older | app_core::feed::FeedAct::Reading { .. }
            ) | Act::Review(_, app_core::review::ReviewAct::Reading { .. })
        );
        if !passive {
            self.quit_at = None;
            self.armed = false;
            // A click calls off a leader left waiting, as a paste does.
            self.leader_at = None;
            self.panel = false;
            // Typing, or a click, goes back to the message.
            self.needs = None;
            if let Act::NewAgent(
                _,
                NewAgentAct::StartFromTyped(_) | NewAgentAct::RepositoryTyped(_),
            ) = &act
                && let Some((_, open)) = &mut self.flyover
            {
                open.typed();
            }
            if let Some(chat) = self.chat().cloned()
                && let Some(panes) = self.panes.get_mut(&chat)
            {
                panes.tray = None;
                if matches!(act, Act::Review(..)) {
                    panes.review_row = None;
                    panes.marking = false;
                }
            }
            // A choice clicked in a list picks it, which closes the list.
            if self
                .flyover
                .as_ref()
                .is_some_and(|(_, open)| !open.written())
            {
                self.flyover = None;
            }
        }
        if let Some(chat) = self.chat().cloned()
            && let Act::Composer(at, ComposerAct::Write(_)) = &act
            && *at == chat
            && let Some(pane) = body.pane(&chat, cx.told())
            && pane.asks.as_ref().is_some_and(|asks| !asks.takes_keys)
        {
            // Words typed as a question appears go on into the message
            // until the person stops for a moment.
            body.act(Act::Asks(chat, AsksAct::KeyPressed), cx);
        }
        body.act(act, cx);
    }

    pub(crate) fn copy_on_select(&self) -> bool {
        self.layout.copy_on_select
    }

    /// The field takes the keys, for the reply to a quote or the message
    /// that carries the review's comments. What is written is read beside
    /// the chat it goes to, so a tool at full size goes back beside it.
    pub(crate) fn composer_keys(&mut self, chat: &ChatId) {
        if self.chat() == Some(chat) {
            self.give(Pane::Composer);
            self.full = false;
        }
    }

    pub(crate) fn on_new_agent(&self) -> bool {
        self.at == At::NewAgent
    }

    pub(crate) fn new_agent(&mut self) {
        self.at = At::NewAgent;
    }

    /// An agent was not started: whoever waits in its chat goes back to
    /// what they wrote, which says why. Keys held meanwhile are taken by
    /// nothing, so an Enter meant for the chat never starts it again.
    pub(crate) fn not_made(&mut self, chat: &ChatId, now: Ms) {
        if self.chat() == Some(chat) {
            self.at = At::NewAgent;
            self.held = Some(now);
        }
    }

    /// The agent of a chat was settled or deleted from here.
    pub(crate) fn left(&mut self, chat: &ChatId) {
        if self.chat() == Some(chat) {
            self.home();
        }
    }

    pub(crate) fn selected(&mut self, words: Option<String>) {
        self.selection = words.filter(|words| !words.is_empty());
    }

    pub(crate) fn size(&mut self, cols: u16) {
        self.cols = cols;
    }

    // --- settling -----------------------------------------------------------

    /// Makes good where the person is after everything else has settled.
    pub(crate) fn settle(&mut self, body: &mut Body, cx: &mut Cx<'_>) -> bool {
        let mut moved = false;
        self.layout.settle(cx);
        // The profile the client was started for comes in front once;
        // after that the person may switch.
        if let Some(profile) = self.profile.take() {
            body.accounts.switch(profile);
            moved = true;
        }
        if let Some(id) = self.open.clone()
            && let Some(profile) = body.accounts.current().cloned()
            && let Have::Have(fleet) | Have::Reconnecting(fleet) = cx.told().fleet(&profile)
            && let Some(agent) = fleet.agents().find(|agent| agent.agent_id == id)
        {
            self.open = None;
            let chat = ChatId {
                profile,
                agent: app_core::agent_key(agent),
            };
            self.open(body, chat);
            moved = true;
        }
        if let Some(chat) = self.chat().cloned() {
            let gone = body.chats.get(&chat).and_then(app_core::Chat::gone);
            if let Some(why) = gone {
                let name = body
                    .pane(&chat, cx.told())
                    .map(|pane| pane.agent.name.clone());
                let fleet = cx.told().fleet_so_far(&chat.profile);
                let device =
                    fleet.and_then(|fleet| Some(fleet.device_name(fleet.host(&chat.agent.host)?)));
                let notice = Notice::Gone {
                    why,
                    name: name.unwrap_or_default(),
                    device: device.unwrap_or_default(),
                };
                self.say(notice, cx.now);
                self.closed_under(cx.now);
                moved = true;
            }
        }
        if self.flyover.is_some() && self.flyover_here(body, cx.told()).is_none() {
            self.flyover = None;
            moved = true;
        }
        // A list that something on the page opened, rather than its letter.
        if self.flyover.is_none()
            && let Some(on @ On::NewAgent(profile)) = &self.on(body)
            && let Some(of) = flyover::opened(body, profile, &self.manner, cx.told())
        {
            let open = flyover::open_setting(on, &self.manner, body, of, cx);
            self.flyover = open.map(|open| (on.clone(), open));
            moved = true;
        }
        if self.needs.is_some() && self.needs(body, cx.told()).on.is_none() {
            self.needs = None;
            moved = true;
        }
        self.timers(cx);
        moved
    }

    fn timers(&mut self, cx: &mut Cx<'_>) {
        let now = cx.now;
        if let Some(at) = self.leader_at
            && !self.panel
        {
            if now < at + PANEL_AFTER {
                cx.wake(at + PANEL_AFTER);
            } else {
                self.panel = true;
            }
        }
        if let Some(at) = self.quit_at {
            if now < at + QUIT_WINDOW {
                cx.wake(at + QUIT_WINDOW);
            } else {
                self.quit_at = None;
            }
        }
        if let Some((_, at)) = &self.notice {
            if now < at + NOTICE_FOR {
                cx.wake(at + NOTICE_FOR);
            } else {
                self.notice = None;
            }
        }
        if let Some(at) = self.held {
            if now < at + HOLD_MS {
                cx.wake(at + HOLD_MS);
            } else {
                self.held = None;
            }
        }
    }

    // --- what is shown ------------------------------------------------------

    pub(crate) fn pages(&self) -> std::collections::BTreeSet<Page> {
        let mut pages = std::collections::BTreeSet::new();
        match &self.at {
            At::Home(at) => {
                // Setting up opens by itself where it is shown, so a chat
                // opened from the command line has none in its way.
                pages.insert(Page::Setup);
                pages.insert(Page::Fleet);
                if *at == HomeAt::Devices {
                    pages.insert(Page::Devices);
                }
            }
            At::NewAgent => {
                pages.insert(Page::NewAgent);
            }
            At::Chat(_) => {}
            At::Page(page, _) => {
                pages.insert(*page);
            }
        }
        pages
    }

    /// The tools on screen in the chat, for what they need to be told.
    pub(crate) fn tools(&self) -> std::collections::BTreeSet<Tool> {
        let panes = self.chat().and_then(|chat| self.panes.get(chat));
        panes
            .and_then(|panes| panes.tool.clone())
            .into_iter()
            .collect()
    }

    /// Nothing covers the chat: no help, report or tool over all of it.
    pub(crate) fn chat_uncovered(&self, body: &Body) -> bool {
        let tool = self.chat().and_then(|chat| self.panes.get(chat));
        let full_tool = tool.is_some_and(|panes| panes.tool.is_some()) && self.full;
        self.help.is_none() && !full_tool && !Self::reporting(body)
    }

    pub(crate) fn frame(&self, body: &Body, told: &Told) -> crate::TermFrame {
        let narrow = self.cols < TOOL_BESIDE;
        let at = match &self.at {
            At::Home(_) => crate::At::Home,
            At::NewAgent => crate::At::NewAgent,
            At::Page(page, _) => crate::At::Page(*page),
            At::Chat(chat) => {
                let panes = self.panes.get(chat).cloned().unwrap_or_default();
                let review_marking = panes.tool == Some(Tool::Review) && panes.marking;
                let review_row = (panes.tool == Some(Tool::Review))
                    .then_some(panes.review_row)
                    .flatten()
                    .filter(|key| {
                        body.pane(chat, told)
                            .is_some_and(|pane| pane.review.iter().any(|row| row.key == *key))
                    });
                crate::At::Chat(ChatAt {
                    chat: chat.clone(),
                    overview: panes.tool.is_none() && body.card_open(chat),
                    tool: panes.tool.map(|tool| ToolAt {
                        tool,
                        full: self.full || narrow,
                    }),
                    waiting_picked: self.tray(body, told),
                    steps: told.session(chat).and_then(
                        |session| match app_core::card::next_setting(session.state())? {
                            app_core::card::SettingChange::Mode(_) => Some(Steps::Mode),
                            _ => Some(Steps::Permission),
                        },
                    ),
                    review_row,
                    review_marking,
                    job_picked: self.job_picked(body, told, chat),
                })
            }
        };
        let field = self.field(body, told);
        let keys = self.keys(body, told, field.clone());
        crate::TermFrame {
            at,
            keys,
            field,
            leader: match (self.leader_at, self.panel) {
                (None, _) => Leader::Off,
                (Some(_), false) => Leader::Waiting,
                (Some(_), true) => Leader::Panel,
            },
            help: self.help,
            quitting: self.quit_at.is_some(),
            ended: self.ended,
            notice: self.notice.as_ref().map(|(notice, _)| notice.clone()),
            freeze: self.freeze,
            copy_on_select: self.layout.copy_on_select,
            selected: self.selected_view(body, told),
            narrow,
            answer: self.answer,
            flyover: self.flyover_here(body, told),
            needs: self.needs(body, told),
            sandboxes: Self::has_sandboxes(body, told),
            setting_keys: match self.armed {
                true => self.on(body).map(|on| on.letters()).unwrap_or_default(),
                false => Vec::new(),
            },
        }
    }

    fn selected_view(&self, body: &Body, told: &Told) -> Option<Selected> {
        let words = self.selection.clone()?;
        let chat = self.chat()?;
        let pane = body.pane(chat, told)?;
        let quote = app_core::message::MessageAct::Quote {
            words: words.clone(),
            at: None,
        };
        Some(Selected {
            quote: match pane.composer.field {
                Some(_) => Offer::Ready(Act::Composer(chat.clone(), ComposerAct::Write(quote)))
                    .map(TermIntent::Act),
                None => crate::Offer::Hidden,
            },
            copy: match self.layout.copy_on_select {
                true => crate::Offer::Hidden,
                false => crate::Offer::Ready(TermIntent::Copy(words)),
            },
        })
    }

    /// The field that takes what is typed, once nothing stands in the way.
    fn field(&self, body: &Body, told: &Told) -> Option<FieldId> {
        if Self::reporting(body) {
            return None;
        }
        let profile = body.accounts.current()?;
        if let Some(question) = Self::question(body, told) {
            return match question {
                AgentQuestion::Rename { card, .. } => {
                    let chat = ChatId {
                        profile: profile.clone(),
                        agent: card.agent,
                    };
                    Some(FieldId::AgentName(chat))
                }
                AgentQuestion::Settle { .. } | AgentQuestion::Delete { .. } => None,
            };
        }
        if let Some(flyover) = self.flyover_here(body, told) {
            return flyover.field;
        }
        if self.put_away(body, told).is_some() || self.needs(body, told).on.is_some() {
            return None;
        }
        match &self.at {
            At::Home(HomeAt::Search) => Some(FieldId::AgentSearch(profile.clone().into())),
            At::NewAgent => Some(FieldId::NewAgent(profile.clone().into())),
            At::Chat(chat) => {
                let panes = self.panes.get(chat).cloned().unwrap_or_default();
                let pane = body.pane(chat, told)?;
                // A tool's own text field takes what is typed while that tool
                // has the keys.
                if panes.keys == Pane::Tool {
                    return match &panes.tool {
                        Some(Tool::Review) => {
                            let review = pane.parts.review.as_ref()?.page.as_ref()?;
                            match (&review.writing, panes.finding) {
                                (Some(_), _) => Some(FieldId::ReviewComment(chat.clone())),
                                (None, true) => Some(FieldId::ReviewSearch(chat.clone())),
                                (None, false) => None,
                            }
                        }
                        Some(tool @ (Tool::Files | Tool::Folder(_))) => {
                            let listing = match tool {
                                Tool::Folder(path) => {
                                    app_core::files::Listing::Folder(path.clone())
                                }
                                _ => app_core::files::Listing::Tree,
                            };
                            let finder = app_core::files::Finder::In(listing);
                            let files = Self::files_pane(body, chat, tool, told)?;
                            files.finds.iter().any(|find| find.at == finder).then(|| {
                                FieldId::FindFiles(
                                    app_core::files::FilesOf::Agent(chat.clone()),
                                    finder,
                                )
                            })
                        }
                        Some(tool @ Tool::File(id)) => {
                            let files = Self::files_pane(body, chat, tool, told)?;
                            let open = files.open.iter().find(|file| file.id == *id)?;
                            open.search.as_ref()?;
                            Some(FieldId::FileSearch(
                                app_core::files::FilesOf::Agent(chat.clone()),
                                *id,
                            ))
                        }
                        _ => None,
                    };
                }
                if panes.keys != Pane::Composer || self.tray(body, told).is_some() {
                    return None;
                }
                if pane.asks.as_ref().is_some_and(|asks| asks.takes_keys) {
                    return None;
                }
                pane.composer.field.as_ref()?;
                Some(FieldId::Message(chat.clone()))
            }
            At::Home(_) | At::Page(..) => None,
        }
    }

    /// The job `x` asks to stop, while the overview has the keys.
    fn job_picked(&self, body: &Body, told: &Told, chat: &ChatId) -> Option<usize> {
        let panes = self.panes.get(chat)?;
        if panes.tool.is_some() || panes.keys != Pane::Overview {
            return None;
        }
        panes.job_picked(body.pane(chat, told)?.card.as_ref()?)
    }

    fn keys(&self, body: &Body, told: &Told, field: Option<FieldId>) -> Keys {
        if Self::reporting(body) {
            return Keys::Report;
        }
        if self.help.is_some() {
            return Keys::Help;
        }
        if self.setting_up(body) {
            return Keys::Setup;
        }
        if self.put_away(body, told).is_some() {
            return Keys::Sheet;
        }
        if let At::Page(page, _) = &self.at {
            return Keys::Page(*page);
        }
        if self.leader_at.is_some() {
            return Keys::Leader;
        }
        if self.held.is_some() {
            return Keys::Held;
        }
        if let Some(field) = field {
            return Keys::Field(field);
        }
        if self.flyover_here(body, told).is_some() {
            return Keys::Flyover;
        }
        if Self::question(body, told).is_some() {
            return Keys::Question;
        }
        if self.needs(body, told).on.is_some() {
            return Keys::Needs;
        }
        match &self.at {
            At::Home(HomeAt::Devices) => Keys::Devices,
            At::Chat(chat) => {
                let panes = self.panes.get(chat).cloned().unwrap_or_default();
                match (panes.tool, panes.keys) {
                    (Some(tool), Pane::Tool) => Keys::Tool(chat.clone(), tool),
                    (_, Pane::Composer) if self.tray(body, told).is_some() => {
                        Keys::Waiting(chat.clone())
                    }
                    (_, Pane::Overview) => Keys::Overview(chat.clone()),
                    _ if body
                        .pane(chat, told)
                        .and_then(|pane| pane.asks.clone())
                        .is_some_and(|asks| asks.takes_keys) =>
                    {
                        Keys::Ask(chat.clone())
                    }
                    _ => Keys::Chat(chat.clone()),
                }
            }
            _ => Keys::List,
        }
    }
}

/// The messages waiting under the feed, oldest first, each with what Enter
/// and Backspace do to it: those queued behind the turn, then this
/// client's on their way into the queue or that may not have arrived.
fn waiting(composer: &app_core::composer::ComposerView) -> Vec<(Offer, Offer)> {
    use app_core::composer::{Lands, Underway};
    let queued = composer.queue.iter();
    let queued = queued.map(|queued| (queued.send_now.clone(), queued.withdraw.clone()));
    let underway = composer.underway.iter().filter_map(|underway| {
        let prompt = &underway.prompt;
        match prompt.underway {
            Underway::MayNotHaveArrived => {
                Some((underway.resend.clone(), underway.discard.clone()))
            }
            Underway::Sending { .. } if prompt.lands == Lands::Queue => {
                Some((Offer::Hidden, Offer::Hidden))
            }
            Underway::Sending { .. } => None,
        }
    });
    queued.chain(underway).collect()
}

/// Presses what the screen offers, if it offers it.
fn press(body: &mut Body, offer: &Offer, cx: &mut Cx<'_>) {
    if let Offer::Ready(act) = offer {
        body.act(act.clone(), cx);
    }
}

/// Presses what is offered, and says the key was taken either way.
fn pressed(body: &mut Body, offer: &Offer, cx: &mut Cx<'_>) -> bool {
    press(body, offer, cx);
    true
}
