//! What the window shows of where the person is, and what its menus offer.
//! Each item is about where the person is as it is drawn, and carries what
//! it is about: chosen a moment later it still acts on that.

use std::collections::BTreeMap;

use app_core::files::{FilesAct, FilesOf, FindAct, Finder, Listing};
use app_core::fleet::Walk as Arrow;
use app_core::kit::{ChatId, Have, Keyboard, KeysTarget, Offer, ProfileId, Told};
use app_core::review::ReviewAct;
use app_core::terminals::TerminalsAct;
use app_core::{Act, Body, ByteKey, FieldId, Page, Why};

use crate::history::Way;
use crate::place::{Place, Rail};
use crate::screen::{
    DeskFrame, DeskOffer, DeviceFilesView, MenuView, NotMadeNotice, SidebarView, TabView,
    ToolsView, UsageAt, Windows,
};
use crate::start::CodeStep;
use crate::tools::Shows;
use crate::{DeskIntent, SidebarAct, ToolsAct, WindowAct};

pub(crate) fn ready(intent: DeskIntent) -> DeskOffer {
    Offer::Ready(intent)
}

/// What a device is called, once its profile's fleet has said.
fn device_name(profile: &ProfileId, host: &[u8], told: &Told) -> String {
    let fleet = told.fleet_so_far(profile);
    let name = fleet.and_then(|fleet| Some(fleet.device_name(fleet.host(host)?)));
    name.unwrap_or_default()
}

/// Opens the search of a device's files, by the names listed.
fn device_find(of: &FilesOf) -> DeskIntent {
    let find = FilesAct::Find(Finder::In(Listing::Tree), FindAct::Open);
    DeskIntent::Act(Act::Files(of.clone(), find))
}

/// Ready, unless there is a reason it cannot be done.
fn unless(not: Option<Why>, intent: DeskIntent) -> DeskOffer {
    match not {
        None => Offer::Ready(intent),
        Some(why) => Offer::Disabled(why),
    }
}

/// Whether the chat is of a subagent its parent's provider runs, which has
/// no folder of its own to review or look through.
fn of_another(chat: &ChatId, told: &Told) -> bool {
    told.session(chat)
        .is_some_and(|session| session.state().native())
}

impl Place {
    pub(crate) fn frame(&self, body: &Body, told: &Told, keys: &Keyboard) -> DeskFrame {
        let current = body.accounts.current();
        let profile = current.and_then(|id| Some((id, body.profiles.get(id)?)));
        let walk = self.walk();
        let usage = profile.and_then(|(id, at)| at.usage.accounts(id, told));
        DeskFrame {
            windows: Windows {
                main: self.main,
                settings: self.settings,
                close_settings: ready(DeskIntent::Window(WindowAct::CloseSettings)),
            },
            rail: self.rail,
            chat: self.centre().cloned(),
            sidebar: self.sidebar_view(body, told, keys),
            tools: self.tools_view(body, told),
            menu: self.menu(body, told),
            code_size: self.start.code_size,
            device: self.device_shown().map(|device| DeviceFilesView {
                of: device.of.clone(),
                device: device_name(device.of.profile(), device.of.host(), told),
                list_beside: self.start.list_beside,
                list_over: device.over,
                find: ready(device_find(&device.of)),
                close: ready(DeskIntent::CloseFiles),
            }),
            usage: usage.clone(),
            usage_at: usage
                .iter()
                .flat_map(|usage| &usage.accounts)
                .map(|account| UsageAt {
                    account: account.key.clone(),
                    open: ready(DeskIntent::UsageAt(account.key.clone())),
                })
                .collect(),
            picker: self.picker_view(body, told),
            waiting: profile.and_then(|(_, at)| at.new_agent.begins()),
            notices: self.notices(body, told),
            not_made: walk
                .and_then(|walk| walk.not_made.clone())
                .map(|not_made| NotMadeNotice {
                    not_made,
                    put_away: ready(DeskIntent::PutAwayNotMade),
                }),
        }
    }

    fn sidebar_view(&self, body: &Body, told: &Told, keys: &Keyboard) -> SidebarView {
        let settled = self.walk().is_some_and(|walk| walk.settled);
        let stops = self.stops(body, told);
        let front = self.front.as_ref();
        let typed = front.and_then(|profile| body.profiles.get(profile));
        let typed = typed.is_some_and(|at| at.fleet.typed());
        let field =
            front.map(|profile| KeysTarget::Field(FieldId::AgentSearch(ByteKey(profile.clone()))));
        let wanted = keys.wanted().map(|wanted| wanted.target);
        let keyed = field.is_some_and(|field| keys.at() == Some(&field) || wanted == Some(field));
        SidebarView {
            on: self.sidebar,
            fits: self.fits,
            alone: self.list_alone(),
            settled,
            search: !settled && (typed || keyed),
            lit: self.lit(&stops, told).flatten(),
            show_settled: match settled {
                true => Offer::Hidden,
                false => ready(DeskIntent::Sidebar(SidebarAct::Settled(true))),
            },
            show_others: match settled {
                true => ready(DeskIntent::Sidebar(SidebarAct::Settled(false))),
                false => Offer::Hidden,
            },
            new_agent: match stops.contains(&None) {
                true => ready(DeskIntent::OpenPage(Page::NewAgent)),
                false => Offer::Hidden,
            },
            open_found: match stops.iter().any(Option::is_some) {
                true => ready(DeskIntent::Sidebar(SidebarAct::OpenFound)),
                false => Offer::Hidden,
            },
        }
    }

    fn tools_view(&self, body: &Body, told: &Told) -> Option<ToolsView> {
        let chat = self.chat_shown()?;
        let tools = self.tools.get(chat);
        let of = |act| DeskIntent::Tools(chat.clone(), act);
        let front = tools.and_then(|tools| tools.front()).map(|tab| tab.id);
        let tabs = tools.into_iter().flat_map(|tools| &tools.tabs);
        let mut called: BTreeMap<String, u32> = BTreeMap::new();
        let mut name = |shows: &Shows| {
            let of = body.chats.get(chat)?;
            match *shows {
                Shows::File(file) => of.files.name(file),
                Shows::Page(page) => of.previews.name(page),
                Shows::Terminal(view) => {
                    let name = of.terminals.name(chat, view, told)?;
                    let nth = called.entry(name.clone()).or_default();
                    *nth += 1;
                    Some(match *nth {
                        1 => name,
                        nth => format!("{name} {nth}"),
                    })
                }
                Shows::Choosing | Shows::Review | Shows::Files => None,
            }
        };
        let tabs = tabs.map(|tab| TabView {
            id: tab.id,
            name: name(&tab.shows).unwrap_or_default(),
            shows: tab.shows.clone(),
            front: Some(tab.id) == front,
            zoom: tab.zoom,
            show: ready(of(ToolsAct::Show(tab.id))),
            close: ready(of(ToolsAct::Close(tab.id))),
        });
        let own: fn(DeskIntent) -> DeskOffer = match of_another(chat, told) {
            true => |_| Offer::Hidden,
            false => ready,
        };
        Some(ToolsView {
            chat: chat.clone(),
            device: device_name(&chat.profile, &chat.agent.host, told),
            open: tools.is_some_and(|tools| tools.open),
            wide: tools.is_some_and(|tools| tools.wide()),
            tabs: tabs.collect(),
            new_tab: ready(of(ToolsAct::NewTab)),
            list_beside: self.start.list_beside,
            list_over: tools.is_some_and(|tools| tools.list_over),
            review: own(of(ToolsAct::Open(Shows::Review))),
            files: own(of(ToolsAct::Open(Shows::Files))),
            previews: match app_core::previews::target(chat, told).is_some() {
                true => ready(of(ToolsAct::Browser)),
                false => Offer::Disabled(Why::NoPreview),
            },
        })
    }

    fn menu(&self, body: &Body, told: &Told) -> MenuView {
        // Nothing changes a place nobody can see: not with the main window
        // shut, nor while setting up has it.
        let setting_up = self.setting_up(body).then_some(Why::SettingUp);
        let off = match self.main {
            true => setting_up.clone(),
            false => Some(Why::WindowShut),
        };
        let on = off.is_none();
        let chat = self.chat_shown().filter(|_| on);
        let tools = chat.and_then(|chat| Some((chat, self.tools.get(chat)?)));
        let shown = self.tools_shown();
        let tab = shown.and_then(|(chat, tools)| Some((chat, tools.front()?)));
        let terminal = tab.map(|(_, tab)| &tab.shows);
        let terminal_shown = matches!(terminal, Some(Shows::Terminal(_)));
        let searched = matches!(
            terminal,
            Some(Shows::Files | Shows::Review | Shows::File(_))
        );
        let review = chat.filter(|_| matches!(terminal, Some(Shows::Review)));
        let change = |act| match review {
            Some(chat) => ready(DeskIntent::Act(Act::Review(chat.clone(), act))),
            None => Offer::Disabled(off.clone().unwrap_or(Why::NothingInFront)),
        };
        // Where there is no terminal yet, one starts once the device says
        // it runs them.
        let starts = chat.is_some_and(|chat| {
            matches!(told.terminals(chat), Have::Have(_) | Have::Reconnecting(_))
        });
        let terminals = tools
            .is_some_and(|(_, tools)| tools.last(|it| matches!(it, Shows::Terminal(_))).is_some());
        // A provider's subagent has tools once it has something to show.
        let offers_tools = chat.is_some_and(|chat| {
            !of_another(chat, told) || tools.is_some_and(|(_, tools)| tools.holds())
        });
        let own_files = chat.is_some_and(|chat| !of_another(chat, told));
        let of = |act| chat.map(|chat| DeskIntent::Tools(chat.clone(), act));
        let tool = |not: Option<Why>, act| match of(act) {
            Some(intent) => unless(not, intent),
            None => Offer::Disabled(off.clone().unwrap_or(Why::NothingInFront)),
        };
        let unless_not = |may: bool, why: Why| (!may).then_some(why);
        let walk = self.walk();
        let can = |way| walk.is_some_and(|walk| walk.can(way, |chat| Place::exists(chat, told)));
        let go = |way| {
            let nowhere = unless_not(can(way), Why::NowhereToGo);
            unless(off.clone().or(nowhere), DeskIntent::Go(way))
        };
        let sandboxes =
            (body.accounts.current()).is_some_and(|id| app_core::sandboxes::offered(id, told));
        let secrets =
            (body.accounts.current()).is_some_and(|id| app_core::secrets::offered(id, told));
        let alone = matches!(self.rail, Rail::Sandboxes | Rail::Secrets);
        let no_list = alone.then_some(Why::NothingInFront);
        let agent = chat.and_then(|chat| {
            let fleet = &body.profiles.get(&chat.profile)?.fleet;
            fleet.agent_menu(chat, told)
        });
        MenuView {
            new_agent: unless(setting_up, DeskIntent::OpenPage(Page::NewAgent)),
            find: match (of(ToolsAct::Find), self.device_shown()) {
                (Some(find), _) if searched => ready(find),
                (None, Some(device)) => unless(off.clone(), device_find(&device.of)),
                _ => unless(off.clone(), DeskIntent::Sidebar(SidebarAct::Find)),
            },
            go_to_file: tool(unless_not(own_files, Why::NoFolder), ToolsAct::GoToFile),
            close: ready(match tab.filter(|_| on) {
                Some((chat, tab)) => DeskIntent::Tools(chat.clone(), ToolsAct::Close(tab.id)),
                None => DeskIntent::Window(WindowAct::Close),
            }),
            closes_tab: on && tab.is_some(),
            sidebar_shown: self.a_list_shown(),
            sidebar: unless(
                off.clone().or(no_list),
                DeskIntent::Sidebar(SidebarAct::Toggle),
            ),
            tools_shown: shown.is_some(),
            tools: tool(unless_not(offers_tools, Why::NoFolder), ToolsAct::Toggle),
            tools_wide: self.covered(),
            wide: tool(
                unless_not(shown.is_some(), Why::NothingInFront),
                ToolsAct::Wide(!self.covered()),
            ),
            terminal_shown,
            terminal: tool(
                unless_not(terminals || starts, Why::NoTerminals),
                ToolsAct::Terminal,
            ),
            new_terminal: match chat {
                Some(chat) => {
                    let new = Act::Terminals(chat.clone(), TerminalsAct::New);
                    unless(unless_not(starts, Why::NoTerminals), DeskIntent::Act(new))
                }
                None => Offer::Disabled(off.clone().unwrap_or(Why::NothingInFront)),
            },
            next_change: change(ReviewAct::NextChange),
            previous_change: change(ReviewAct::PreviousChange),
            next_file: change(ReviewAct::NextFile),
            previous_file: change(ReviewAct::PreviousFile),
            larger: unless(off.clone(), DeskIntent::Code(CodeStep::Larger)),
            smaller: unless(off.clone(), DeskIntent::Code(CodeStep::Smaller)),
            usual_size: unless(off.clone(), DeskIntent::Code(CodeStep::Usual)),
            sizes_page: matches!(terminal, Some(Shows::Page(_))),
            agents: unless(off.clone(), DeskIntent::OpenPage(Page::Fleet)),
            devices: unless(off.clone(), DeskIntent::OpenPage(Page::Devices)),
            usage: unless(off.clone(), DeskIntent::OpenPage(Page::Usage)),
            sandboxes: match sandboxes {
                true => unless(off.clone(), DeskIntent::OpenPage(Page::Sandboxes)),
                false => Offer::Hidden,
            },
            secrets: match secrets {
                true => unless(off.clone(), DeskIntent::OpenPage(Page::Secrets)),
                false => Offer::Hidden,
            },
            settings: ready(DeskIntent::OpenPage(Page::Settings)),
            back: go(Way::Back),
            forward: go(Way::Forward),
            next_agent: unless(
                off.clone(),
                DeskIntent::Sidebar(SidebarAct::Step(Arrow::Down)),
            ),
            previous_agent: unless(
                off.clone(),
                DeskIntent::Sidebar(SidebarAct::Step(Arrow::Up)),
            ),
            agent,
        }
    }
}
