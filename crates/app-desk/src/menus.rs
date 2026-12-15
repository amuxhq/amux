//! What the window shows of where the person is, and what its menus offer.
//! Each item is about where the person is as it is drawn, and carries what
//! it is about: chosen a moment later it still acts on that.

use app_core::files::{FilesAct, FilesOf, FindAct, Finder, Listing};
use app_core::fleet::Walk as Arrow;
use app_core::kit::{ChatId, Have, Offer, Told};
use app_core::review::ReviewAct;
use app_core::{Act, Body, Page};

use crate::history::Way;
use crate::place::Place;
use crate::screen::{
    DeskFrame, DeskOffer, DeviceFilesView, MenuView, PickerView, SidebarView, TabView, ToolsView,
    Windows,
};
use crate::start::CodeStep;
use crate::tools::Shows;
use crate::{DeskIntent, SidebarAct, ToolsAct, WindowAct};

fn ready(intent: DeskIntent) -> DeskOffer {
    Offer::Ready(intent)
}

/// Opens the search of a device's files, by the names listed.
fn device_find(of: &FilesOf) -> DeskIntent {
    let find = FilesAct::Find(Finder::In(Listing::Tree), FindAct::Open);
    DeskIntent::Act(Act::Files(of.clone(), find))
}

fn when(may: bool, intent: DeskIntent) -> DeskOffer {
    match may {
        true => Offer::Ready(intent),
        false => Offer::Disabled(()),
    }
}

/// Whether the chat is of a subagent its parent's provider runs, which has
/// no folder of its own to review or look through.
fn of_another(chat: &ChatId, told: &Told) -> bool {
    told.session(chat)
        .is_some_and(|session| session.state().native())
}

impl Place {
    pub(crate) fn frame(&self, body: &Body, told: &Told) -> DeskFrame {
        let current = body.accounts.current();
        let profile = current.and_then(|id| Some((id, body.profiles.get(id)?)));
        let walk = self.walk();
        DeskFrame {
            windows: Windows {
                main: self.main,
                settings: self.settings,
                close: ready(DeskIntent::Window(WindowAct::Close)),
                close_settings: ready(DeskIntent::Window(WindowAct::CloseSettings)),
            },
            rail: self.rail,
            chat: self.centre().cloned(),
            sidebar: self.sidebar_view(body, told),
            tools: self.tools_view(told),
            menu: self.menu(body, told),
            code_size: self.start.code_size,
            picker: self.picker.as_ref().map(|(chat, command)| PickerView {
                chat: chat.clone(),
                command: *command,
                put_away: ready(DeskIntent::PutAwayPicker),
            }),
            device: self.device_shown().map(|device| DeviceFilesView {
                of: device.of.clone(),
                find: ready(device_find(&device.of)),
                close: ready(DeskIntent::CloseFiles),
            }),
            usage: profile.and_then(|(id, at)| at.usage.accounts(id, told)),
            waiting: profile.and_then(|(_, at)| at.new_agent.begins()),
            not_made: walk.and_then(|walk| walk.not_made.clone()),
        }
    }

    fn sidebar_view(&self, body: &Body, told: &Told) -> SidebarView {
        let settled = self.walk().is_some_and(|walk| walk.settled);
        let stops = self.stops(body, told);
        SidebarView {
            on: self.sidebar,
            settled,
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
        }
    }

    fn tools_view(&self, told: &Told) -> Option<ToolsView> {
        let chat = self.chat_shown()?;
        let tools = self.tools.get(chat);
        let of = |act| DeskIntent::Tools(chat.clone(), act);
        let front = tools.and_then(|tools| tools.front()).map(|tab| tab.id);
        let tabs = tools.into_iter().flat_map(|tools| &tools.tabs);
        let tabs = tabs.map(|tab| TabView {
            id: tab.id,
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
            open: tools.is_some_and(|tools| tools.open),
            wide: tools.is_some_and(|tools| tools.wide()),
            tabs: tabs.collect(),
            new_tab: ready(of(ToolsAct::NewTab)),
            review: own(of(ToolsAct::Open(Shows::Review))),
            files: own(of(ToolsAct::Open(Shows::Files))),
            previews: match app_core::previews::target(chat, told).is_some() {
                true => ready(of(ToolsAct::Browser)),
                false => Offer::Disabled(()),
            },
        })
    }

    fn menu(&self, body: &Body, told: &Told) -> MenuView {
        // Nothing changes a place nobody can see: not with the main window
        // shut, nor while setting up has it.
        let on = self.main && !self.setting_up(body);
        let chat = self.chat_shown().filter(|_| on);
        let tools = chat.and_then(|chat| Some((chat, self.tools.get(chat)?)));
        let shown = self.tools_shown();
        let terminal = shown
            .and_then(|(_, tools)| tools.front())
            .map(|tab| &tab.shows);
        let terminal_shown = matches!(terminal, Some(Shows::Terminal(_)));
        let searched = matches!(
            terminal,
            Some(Shows::Files | Shows::Review | Shows::File(_))
        );
        let review = chat.filter(|_| matches!(terminal, Some(Shows::Review)));
        let change = |act| match review {
            Some(chat) => ready(DeskIntent::Act(Act::Review(chat.clone(), act))),
            None => Offer::Disabled(()),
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
        let tool = |may: bool, act| match of(act) {
            Some(intent) => when(on && may, intent),
            None => Offer::Disabled(()),
        };
        let walk = self.walk();
        let can = |way| walk.is_some_and(|walk| walk.can(way, |chat| Place::exists(chat, told)));
        let agent = chat.and_then(|chat| {
            let fleet = &body.profiles.get(&chat.profile)?.fleet;
            fleet.agent(chat, told)?.menu
        });
        MenuView {
            new_agent: when(!self.setting_up(body), DeskIntent::OpenPage(Page::NewAgent)),
            find: match (of(ToolsAct::Find), self.device_shown()) {
                (Some(find), _) if searched => ready(find),
                (None, Some(device)) => when(on, device_find(&device.of)),
                _ => when(on, DeskIntent::Sidebar(SidebarAct::Find)),
            },
            go_to_file: tool(own_files, ToolsAct::GoToFile),
            sidebar_shown: self.sidebar_shown(),
            sidebar: when(on, DeskIntent::Sidebar(SidebarAct::Toggle)),
            tools_shown: shown.is_some(),
            tools: tool(offers_tools, ToolsAct::Toggle),
            tools_wide: self.covered(),
            wide: tool(shown.is_some(), ToolsAct::Wide(!self.covered())),
            terminal_shown,
            terminal: tool(terminals || starts, ToolsAct::Terminal),
            next_change: change(ReviewAct::NextChange),
            previous_change: change(ReviewAct::PreviousChange),
            next_file: change(ReviewAct::NextFile),
            previous_file: change(ReviewAct::PreviousFile),
            larger: when(on, DeskIntent::Code(CodeStep::Larger)),
            smaller: when(on, DeskIntent::Code(CodeStep::Smaller)),
            usual_size: when(on, DeskIntent::Code(CodeStep::Usual)),
            agents: when(on, DeskIntent::OpenPage(Page::Fleet)),
            devices: when(on, DeskIntent::OpenPage(Page::Devices)),
            usage: when(on, DeskIntent::OpenPage(Page::Usage)),
            settings: ready(DeskIntent::OpenPage(Page::Settings)),
            back: when(on && can(Way::Back), DeskIntent::Go(Way::Back)),
            forward: when(on && can(Way::Forward), DeskIntent::Go(Way::Forward)),
            next_agent: when(on, DeskIntent::Sidebar(SidebarAct::Step(Arrow::Down))),
            previous_agent: when(on, DeskIntent::Sidebar(SidebarAct::Step(Arrow::Up))),
            agent,
        }
    }
}
