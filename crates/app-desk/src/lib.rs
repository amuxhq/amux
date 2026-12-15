//! The desktop app, on macOS and Windows: one window with the list of
//! agents, a chat, and the tools beside it.

uniffi::setup_scaffolding!("amux_app_desk");

mod screen;

use std::collections::{BTreeMap, BTreeSet};

use app_core::accounts::Holder;
use app_core::asks::Questions;
use app_core::card::Overview;
use app_core::composer::ComposerNews;
use app_core::files::{FilesNews, FilesOf};
use app_core::kit::{ChatId, Cx, Depth, HostFacts, Interest, SessionWant, Told};
use app_core::new_agent::{Manner, NewAgentNews, NotMade};
use app_core::review::{ReviewAct, ReviewPlace};
use app_core::settings::Switch;
use app_core::{Act, Body, ByteKey, Core, News, Page, Screen, Shape, Tool, Wanted};
pub use screen::{DeskChanges, DeskFrame, DeskPart};

/// The desktop app's core.
pub type DeskCore = Core<Desk>;

pub type DeskScreen = Screen<DeskFrame>;

#[derive(Debug)]
pub enum Desk {}

#[derive(Clone, Debug, Default)]
pub struct DeskConfig {
    pub manner: Manner,
    pub holder: Holder,
}

/// Where the person is.
#[derive(Debug, Default)]
pub struct Place {
    chat: Option<ChatId>,
    pages: BTreeSet<Page>,
    /// The chats whose review stands beside them.
    not_made: Option<NotMade>,
    /// What is open beside each chat. It stays until it is closed, whatever
    /// chat they go to.
    tools: BTreeMap<ChatId, Tools>,
    /// The device whose files are looked through, over everything else.
    device: Option<(FilesOf, Tools)>,
}

#[derive(Debug, Default)]
struct Tools {
    open: BTreeSet<Tool>,
    /// The file beside the folders: the next one opened takes its place.
    file: Option<u64>,
}

impl Place {
    fn open(&mut self, body: &mut Body, chat: ChatId) {
        body.accounts.switch(chat.profile.clone());
        self.chat = Some(chat);
        self.pages.remove(&Page::NewAgent);
    }

    fn tools(&mut self, of: &FilesOf) -> Option<&mut Tools> {
        match of {
            FilesOf::Agent(chat) => Some(self.tools.entry(chat.clone()).or_default()),
            FilesOf::Device { .. } => {
                let device = self.device.as_mut().filter(|(device, _)| device == of);
                device.map(|(_, tools)| tools)
            }
        }
    }

    fn heard_of(&mut self, body: &mut Body, of: &FilesOf, news: FilesNews) {
        let (Some(tools), Some(files)) = (self.tools(of), body.files(of)) else {
            return;
        };
        match news {
            FilesNews::Folder(path) => {
                files.look_at(&path);
                tools.open.insert(Tool::Files);
            }
            FilesNews::File { id, aside } => {
                tools.open.insert(Tool::File(id));
                if !aside {
                    tools.open.insert(Tool::Files);
                    if let Some(was) = tools.file.replace(id) {
                        files.close(was);
                        tools.open.remove(&Tool::File(was));
                    }
                }
            }
            FilesNews::Closed(id) => {
                tools.open.remove(&Tool::File(id));
                tools.file = tools.file.filter(|file| *file != id);
            }
            FilesNews::Page(_) => {
                tools.open.insert(Tool::Previews);
            }
            FilesNews::Change { .. } => {
                tools.open.insert(Tool::Review);
            }
            FilesNews::NewAgent { .. } => {
                self.device = None;
                self.pages.insert(Page::NewAgent);
            }
            FilesNews::Refer { .. } => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DeskIntent {
    Act(Act),
    OpenChat(ChatId),
    CloseChat,
    OpenPage(Page),
    ClosePage(Page),
    /// Opens something beside the chat that is open.
    OpenTool(Tool),
    CloseTool(Tool),
    /// Looks through a device's own files.
    OpenFilesOf {
        profile: ByteKey,
        host: ByteKey,
    },
    CloseFiles,
}

impl From<Act> for DeskIntent {
    fn from(act: Act) -> Self {
        Self::Act(act)
    }
}

impl Shape for Desk {
    type Config = DeskConfig;
    type Nav = Place;
    type Intent = DeskIntent;
    type Frame = DeskFrame;

    const QUESTIONS: Questions = Questions::Together;
    const OVERVIEW: Overview = Overview::Beside;
    const RESTARTS_IN_FRONT: bool = false;

    fn new(_: DeskConfig) -> Place {
        Place::default()
    }

    fn holder(config: &DeskConfig) -> Holder {
        config.holder
    }

    fn manner(config: &DeskConfig) -> Manner {
        config.manner.clone()
    }

    fn go(place: &mut Place, body: &mut Body, intent: DeskIntent, cx: &mut Cx<'_>) {
        match intent {
            DeskIntent::Act(act) => body.act(act, cx),
            DeskIntent::OpenChat(chat) => place.open(body, chat),
            DeskIntent::CloseChat => place.chat = None,
            DeskIntent::OpenPage(page) => {
                if page == Page::NewAgent {
                    place.not_made = None;
                }
                place.pages.insert(page);
            }
            DeskIntent::ClosePage(page) => {
                place.pages.remove(&page);
            }
            DeskIntent::OpenTool(tool) => {
                if let Some(chat) = place.chat.clone() {
                    place.tools.entry(chat).or_default().open.insert(tool);
                }
            }
            DeskIntent::CloseTool(tool) => {
                let Some(chat) = place.chat.as_ref() else {
                    return;
                };
                if let Some(tools) = place.tools.get_mut(chat) {
                    tools.open.remove(&tool);
                }
                // A review closed opens afresh the next time.
                if let (Tool::Review, Some(at)) = (tool, body.chats.get_mut(chat)) {
                    at.review.close();
                }
            }
            DeskIntent::OpenFilesOf { profile, host } => {
                let mut tools = Tools::default();
                tools.open.insert(Tool::Files);
                place.device = Some((FilesOf::Device { profile, host }, tools));
            }
            DeskIntent::CloseFiles => place.device = None,
        }
    }

    fn said(place: &mut Place, body: &mut Body, news: News, cx: &mut Cx<'_>) {
        match news {
            News::Composer(chat, ComposerNews::Sent) => {
                if let Some(at) = body.chats.get_mut(&chat) {
                    at.feed.to_newest(&chat, cx);
                }
            }
            News::AlwaysReport => body.settings.set(Switch::AutoReports, true),
            News::NewAgent(NewAgentNews::Started(chat)) => place.open(body, chat),
            // What was written is shown where the person was waiting for it.
            // Anyone busy elsewhere is told, and stays where they are.
            News::NewAgent(NewAgentNews::NotMade(not_made)) => {
                if place.chat.as_ref() == Some(&not_made.chat) {
                    place.chat = None;
                    place.pages.insert(Page::NewAgent);
                }
                if !place.pages.contains(&Page::NewAgent) || !not_made.on_page {
                    place.not_made = Some(not_made);
                }
            }
            // The terminal comes up beside it once the window has tabs.
            News::OpenChat(chat) | News::OpenTerminal(chat, _) => place.open(body, chat),
            News::OpenReview(chat) => {
                place
                    .tools
                    .entry(chat)
                    .or_default()
                    .open
                    .insert(Tool::Review);
            }
            News::Deleted(chat) => {
                if place.chat.as_ref() == Some(&chat) {
                    place.chat = None;
                }
            }
            // The review goes to the file's changes as it comes up.
            News::Files(FilesOf::Agent(chat), FilesNews::Change { path, line }) => {
                let place = ReviewPlace { path, line };
                body.act(Act::Review(chat, ReviewAct::Open(Some(place))), cx);
            }
            News::Files(of, news) => place.heard_of(body, &of, news),
            // Nothing on screen belongs to another account. What was written
            // for an agent there is kept.
            News::Switched => {
                let front = body.accounts.current();
                place.chat.take_if(|chat| Some(&chat.profile) != front);
                for page in [Page::NewAgent, Page::Devices, Page::Setup] {
                    place.pages.remove(&page);
                }
            }
            // The list stands beside the chat, so there is nowhere to go
            // back to.
            News::Settled(_) => {}
            News::Composer(_, ComposerNews::AskName) => {}
            // Where each of these goes is built with the window.
            News::Composer(_, ComposerNews::Pick(_) | ComposerNews::TakeKeys) => {}
        }
    }

    fn settle(place: &mut Place, body: &mut Body, _: &mut Cx<'_>) -> bool {
        // Nothing stays open beside a chat that is gone.
        (place.tools).retain(|chat, _| body.chats.contains_key(chat));
        false
    }

    fn wanted(place: &Place, _: &Body, facts: &HostFacts) -> Wanted {
        let interest = Interest {
            session: SessionWant {
                depth: Depth::Wide,
                open: true,
            },
            // The list of agents stands beside the chat, every other page
            // over it.
            in_front: facts.active
                && !facts.locked
                && place.device.is_none()
                && place.pages.iter().all(|page| *page == Page::Fleet),
            ..Interest::default()
        };
        let with_tools = place.tools.iter().map(|(chat, tools)| {
            let wanted = Interest {
                keep: !tools.open.is_empty(),
                tools: tools.open.clone(),
                ..Interest::default()
            };
            (chat.clone(), wanted)
        });
        let mut chats: BTreeMap<_, _> = with_tools.collect();
        if let Some(chat) = &place.chat {
            let open = chats.entry(chat.clone()).or_default();
            *open = Interest {
                keep: open.keep,
                tools: std::mem::take(&mut open.tools),
                ..interest
            };
        }
        let device = place.device.iter().filter_map(|(of, tools)| match of {
            FilesOf::Device { profile, host } => {
                Some(((profile.0.clone(), host.0.clone()), tools.open.clone()))
            }
            FilesOf::Agent(_) => None,
        });
        Wanted {
            pages: place.pages.clone(),
            chats,
            devices: device.collect(),
        }
    }

    fn frame(place: &Place, body: &Body, told: &Told) -> DeskFrame {
        let current = body.accounts.current();
        let profile = current.and_then(|id| Some((id, body.profiles.get(id)?)));
        let waiting = profile.and_then(|(_, at)| at.new_agent.begins());
        DeskFrame {
            waiting,
            not_made: place.not_made.clone(),
            chat: place.chat.clone(),
            tools: (place.chat.as_ref())
                .and_then(|chat| place.tools.get(chat))
                .map_or_else(Vec::new, |tools| tools.open.iter().cloned().collect()),
            device: place.device.as_ref().map(|(of, _)| of.clone()),
            usage: profile.and_then(|(id, at)| at.usage.accounts(id, told)),
        }
    }
}
