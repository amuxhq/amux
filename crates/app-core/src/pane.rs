//! What every app's screen is made of beside its own frame: the pages of
//! the profile in front, and the chats that are open.
//!
//! Each is a set of parts, and a native app is handed a part only when it
//! differs from the one it holds.

use std::collections::BTreeMap;

use crate::accounts::{AccountView, AccountsView, LeavingQuestion};
use crate::act::{FieldId, Gone};
use crate::approvals::{KeyUse, Typed};
use crate::asks::AsksView;
use crate::buying::ProView;
use crate::card::CardView;
use crate::composer::ComposerView;
use crate::crashes::CrashesView;
use crate::devices::{DevicesAround, DevicesView};
use crate::feed::{BytesView, FeedMoved, FeedRows, FeedView, RulerView};
use crate::files::{FilesOf, FilesPane, Listing};
use crate::fleet::{AgentListView, AgentQuestion, AgentRows, AgentView, AgentsMoved, AgentsView};
use crate::kit::{ChatId, Given, Handed, KeysWanted, Parts, Shared, Tally, move_rows, rows_moved};
use crate::network::NetworkView;
use crate::new_agent::{NewAgentView, UnsureStart};
use crate::notifications::NotificationsView;
use crate::previews::{PageProblem, PreviewsView};
use crate::reports::{ExportView, ReportView};
use crate::review::{ReviewMap, ReviewRows, ReviewShown};
use crate::sandboxes::{Lacks, SandboxWait, Sandboxes, SandboxesAround, SandboxesPage};
use crate::secrets::{Secrets, SecretsPage};
use crate::settings::{AppearanceView, SettingsPage};
use crate::setup::{SetupScreen, SetupView};
use crate::terminals::{TerminalLines, TerminalState, TerminalsView};
use crate::updates::UpdateView;
use crate::usage::UsagePage;
use crate::{Notice, parts};

/// A page that is not of one chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum Page {
    Fleet,
    NewAgent,
    Devices,
    /// Showing discovered devices on an empty home or a pairing sheet,
    /// without marking the Devices list seen.
    DevicesPeek,
    Setup,
    Usage,
    /// Where sandboxes run, and what they have.
    Sandboxes,
    /// The keys and passwords agents may ask for.
    Secrets,
    Accounts,
    Settings,
    /// Buying Pro in a phone's own store.
    Pro,
}

/// Something of one chat that is on screen beside its words, or over them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum Tool {
    Card,
    Review,
    /// The folders, as a tree.
    Files,
    /// A folder on a page of its own, by the path it was asked for; none is
    /// where the files start.
    Folder(String),
    /// An open file, by its number.
    File(u64),
    Terminal(u64),
    /// A page, by its number.
    Page(u64),
}

parts! {
    /// The pages on screen. One that is absent is not.
    #[derive(Default)]
    Pages,
    /// What a phone's own bars, fields and alerts read of them.
    #[derive(uniffi::Record)]
    NativePages by #[derive(uniffi::Enum)] PagePart {
        /// The list of agents but its rows, which follow on their own.
        fleet: Fleet(Option<AgentListView>),
        devices: Devices(Option<DevicesView>),
        accounts: Accounts(Option<AccountsView>),
        /// How a phone is drawn, wherever the person is; absent on a
        /// computer, which follows its system.
        appearance: Appearance(Option<AppearanceView>),
        /// The account in front, and what there is to say about signing in
        /// wherever the person is. Absent until there is a profile.
        account: Account(Option<AccountView>),
        /// Devices asking to pair with any profile here, and whether the
        /// device list has one not looked at yet, wherever the person is.
        devices_around: DevicesAround(DevicesAround),
        /// What there is to say about the agents wherever the person is, once
        /// there is a profile.
        agents: Agents(Option<AgentsView>),
        /// On screen whenever a crash waits for the person to say what
        /// becomes of it.
        crashes: Crashes(Option<CrashesView>),
        /// A report of a problem, offered or being written, over whatever is
        /// on screen.
        report: Report(Option<ReportView>),
    } and {
        new_agent: Option<NewAgentView>,
        setup: Option<SetupView>,
        usage: Option<UsagePage>,
        sandboxes: Option<SandboxesPage>,
        secrets: Option<SecretsPage>,
        /// This daemon keeps secrets: the way to their page is shown.
        secrets_offered: bool,
        /// What there is about sandboxes wherever the person is.
        sandboxes_around: SandboxesAround,
        /// What there is to say wherever the person is, which clients show the
        /// first of.
        notices: Vec<Notice>,
        /// The first command in a terminal that waits to be given a key,
        /// wherever the person is.
        typed: Option<Typed>,
        settings: Option<SettingsPage>,
        pro: Option<ProView>,
        /// On screen with the settings.
        export: Option<ExportView>,
        /// On screen whenever another amux is in place of this one.
        update: Option<UpdateView>,
        /// What a phone can see of the network it is on, wherever devices
        /// are found; absent on a computer.
        network: Option<NetworkView>,
        /// Whether a phone may notify; absent on a computer.
        notifications: Option<NotificationsView>,
        /// What should take the keyboard once it is on screen.
        keys: Option<KeysWanted>,
    }
}

parts! {
    /// A chat but its rows, which follow on their own.
    ChatParts,
    /// What a phone's own bars, fields and drawer read of it.
    #[derive(uniffi::Record)]
    NativeChat by #[derive(uniffi::Enum)] ChatPart {
        feed: Feed(FeedView),
        agent: Agent(AgentView),
        composer: Composer(ComposerView),
        asks: Asks(Option<AsksView>),
        card: Card(Option<CardView>),
        /// The changes of its agent but their rows, which follow on their own.
        review: Review(Option<ReviewShown>),
        terminals: Terminals(Option<TerminalsView>),
        previews: Previews(Option<PreviewsView>),
    } and {
        ruler: RulerView,
        /// Why it can no longer be served, if it cannot.
        gone: Option<Gone>,
        /// Why its agent is not at work, where that is about the sandbox it
        /// is in.
        sandbox: Option<Notice>,
        /// What could not be brought to that sandbox, while its agent works
        /// where nothing is set up yet.
        sandbox_lacks: Option<Lacks>,
        /// What a tool that has nothing to show yet says of that sandbox
        /// ([`ChatPane::instead_of`]).
        sandbox_wait: Option<SandboxWait>,
        /// What its agent uses of the person's keys just now.
        keys_in_use: Option<KeyUse>,
        /// Nobody knows whether its agent was started.
        start: Option<UnsureStart>,
        review_map: ReviewMap,
        /// The pictures' and files' bytes asked for: whether each is here.
        bytes: Vec<BytesView>,
    }
}

/// A chat that is open.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatPane {
    pub rows: FeedRows,
    /// The lines of the terminal on screen.
    pub terminal: TerminalLines,
    /// The rows of its review, while that is on screen.
    pub review: ReviewRows,
    /// Boxed: the parts run to kilobytes, and a map of panes allocates room
    /// for a node's worth of them however few chats are open, afresh for
    /// every screen.
    pub parts: Box<ChatParts>,
}

impl std::ops::Deref for ChatPane {
    type Target = ChatParts;

    fn deref(&self) -> &ChatParts {
        &self.parts
    }
}

impl ChatPane {
    /// What to draw in place of `tool`: its sandbox is not up, and nothing of
    /// it was here before. `files` are the agent's.
    pub fn instead_of(&self, tool: &Tool, files: Option<&FilesPane>) -> Option<&SandboxWait> {
        let wait = self.sandbox_wait.as_ref()?;
        let nothing = match tool {
            Tool::Card => false,
            Tool::Review => self.review_waits(),
            Tool::Files => files.is_none_or(|files| files.lists_nothing(&Listing::Tree)),
            Tool::Folder(path) => {
                let at = Listing::Folder(path.clone());
                files.is_none_or(|files| files.lists_nothing(&at))
            }
            Tool::File(id) => files.is_none_or(|files| files.reads_nothing(*id)),
            Tool::Terminal(view) => self.terminal_waits(*view),
            Tool::Page(id) => self.page_waits(*id),
        };
        nothing.then_some(wait)
    }

    fn review_waits(&self) -> bool {
        let shown = self.parts.review.as_ref();
        shown.is_none_or(|shown| match (&shown.round, &shown.page) {
            (Some(round), _) => round.opening,
            (None, page) => page.as_ref().is_none_or(|page| page.header.is_none()),
        })
    }

    fn terminal_waits(&self, view: u64) -> bool {
        let Some(terminals) = &self.terminals else {
            return false;
        };
        let shown = terminals.screen.as_ref().filter(|it| it.view == view);
        let tab = terminals.tabs.iter().find(|tab| tab.view == view);
        match shown.map(|it| &it.state).or(tab.map(|tab| &tab.state)) {
            Some(TerminalState::Making | TerminalState::Failed { .. }) | None => true,
            Some(TerminalState::Coming | TerminalState::Lost) => self.terminal.is_empty(),
            Some(TerminalState::Live | TerminalState::Ended { .. }) => false,
        }
    }

    fn page_waits(&self, id: u64) -> bool {
        let mut pages = self.previews.iter().flat_map(|it| &it.pages);
        pages
            .find(|page| page.id == id)
            .is_some_and(|page| page.failure == Some(PageProblem::Unreachable) || page.loads_first)
    }
}

/// An app's whole screen: its own frame, and what is in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screen<F> {
    pub frame: F,
    pub pages: Pages,
    /// The rows of the list of agents.
    pub agents: AgentRows,
    pub chats: BTreeMap<ChatId, ChatPane>,
    /// The files being looked through, of the chats that are open and of
    /// devices.
    pub files: BTreeMap<FilesOf, FilesPane>,
}

impl<F> Screen<F> {
    /// Every text field on screen.
    pub fn fields(&self) -> Vec<(FieldId, Given)> {
        let messages = self.chats.iter().filter_map(|(id, chat)| {
            let given = chat.composer.field.clone()?;
            Some((FieldId::Message(id.clone()), given))
        });
        let review = self.chats.iter().filter_map(|(id, chat)| {
            let page = chat.parts.review.as_ref()?.page.as_ref()?;
            let comment = page.writing.as_ref();
            let comment = comment.map(|writing| {
                let id = FieldId::ReviewComment(id.clone());
                (id, writing.field.clone())
            });
            let search = (FieldId::ReviewSearch(id.clone()), page.search.clone());
            Some(std::iter::once(search).chain(comment))
        });
        let review = review.flatten();
        let settings = self.pages.settings.as_ref();
        let settings = settings.and_then(|page| page.settings.as_ref());
        let settings = settings.into_iter().flat_map(|lines| {
            [
                (FieldId::DeviceName, lines.name.clone()),
                (FieldId::NewRepository, lines.repository.clone()),
            ]
        });
        let account = self.pages.accounts.as_ref();
        let account = account.and_then(|page| match &page.question {
            Some(LeavingQuestion::Delete { typed, .. }) => Some(typed.clone()),
            _ => None,
        });
        let account = account.map(|typed| (FieldId::AccountEmail, typed));
        let devices = self.pages.devices.as_ref();
        let adding = devices.and_then(|page| Some((page, page.adding.as_ref()?)));
        let reply = adding.and_then(|(page, adding)| {
            let question = adding.question.as_ref()?;
            Some((
                FieldId::SshReply(page.profile.clone()),
                question.reply.clone(),
            ))
        });
        let ssh = devices.into_iter().flat_map(|page| {
            let profile = &page.profile;
            let typed = (FieldId::SshTarget(profile.clone()), page.ssh_typed.clone());
            let choosing = page.choosing.iter().flat_map(|choosing| {
                [
                    (
                        FieldId::SshConnectsAs(profile.clone()),
                        choosing.connects_as.clone(),
                    ),
                    (FieldId::SshName(profile.clone()), choosing.name.clone()),
                ]
            });
            std::iter::once(typed).chain(choosing)
        });
        let setup = self.pages.setup.as_ref();
        let setup = setup.and_then(|page| match &page.step.as_ref()?.screen {
            SetupScreen::Welcome(welcome) => Some((
                FieldId::SetupName(page.profile.clone()),
                welcome.name.clone(),
            )),
            _ => None,
        });
        let report = match &self.pages.report {
            Some(ReportView::Open(report)) => Some(report),
            Some(ReportView::Offered { .. }) | None => None,
        };
        let report = report.into_iter().flat_map(|report| {
            let marks = report.marks.iter();
            let marks = marks.map(|mark| (FieldId::ReportMark(mark.id), mark.note.clone()));
            std::iter::once((FieldId::ReportNote, report.note.clone())).chain(marks)
        });
        let page = self.pages.new_agent.iter().flat_map(NewAgentView::fields);
        let search = self.pages.fleet.as_ref();
        let search = search.map(|list| {
            let id = FieldId::AgentSearch(list.profile.clone());
            (id, list.search.clone())
        });
        let name = self.pages.agents.as_ref().and_then(|agents| {
            let Some(AgentQuestion::Rename { card, name, .. }) = &agents.question else {
                return None;
            };
            let chat = ChatId {
                profile: agents.profile.0.clone(),
                agent: card.agent.clone(),
            };
            Some((FieldId::AgentName(chat), name.clone()))
        });
        let terminals = self.chats.iter().filter_map(|(id, chat)| {
            let naming = chat.terminals.as_ref()?.naming.as_ref()?;
            Some((FieldId::TerminalName(id.clone()), naming.name.clone()))
        });
        let addresses = self.chats.iter().flat_map(|(id, chat)| {
            let pages = chat.previews.iter().flat_map(|it| &it.pages);
            pages.map(|page| (FieldId::Address(id.clone(), page.id), page.typed.clone()))
        });
        let finds = self.files.iter().flat_map(|(of, files)| {
            let finds = files.finds.iter();
            finds.map(|find| {
                let id = FieldId::FindFiles(of.clone(), find.at.clone());
                (id, find.words.clone())
            })
        });
        let file_finds = self.files.iter().flat_map(|(of, files)| {
            let searched = files.open.iter();
            searched.filter_map(|file| {
                let id = FieldId::FileSearch(of.clone(), file.id);
                Some((id, file.search.as_ref()?.words.clone()))
            })
        });
        let asks = self
            .chats
            .iter()
            .filter_map(|(id, chat)| Some((id, chat.asks.as_ref()?)))
            .chain(self.pages.typed.iter().map(|it| (&it.place, &it.asks)));
        let asks = asks.flat_map(|(id, asks)| {
            let ask = &asks.card.key;
            let named = move |(field, given)| (FieldId::Ask(id.clone(), ask.clone(), field), given);
            asks.fields().into_iter().map(named)
        });
        let fields = messages
            .chain(review)
            .chain(finds)
            .chain(file_finds)
            .chain(search)
            .chain(name)
            .chain(terminals)
            .chain(addresses)
            .chain(page);
        let fields = fields.chain(asks).chain(settings).chain(account);
        // The profile in front is the one the agents are listed of.
        let agents = self.pages.agents.as_ref();
        let sandboxes = agents.zip(self.pages.sandboxes_around.sheet.as_ref());
        let sandboxes =
            sandboxes.and_then(|(agents, sheet)| Sandboxes::field(&agents.profile, sheet));
        let personal = self.pages.sandboxes.as_ref();
        let personal = personal.and_then(|page| page.personal_page.as_ref()?.instructions.clone());
        let personal = agents.zip(personal);
        let personal = personal
            .map(|(agents, told)| (FieldId::SandboxInstructions(agents.profile.clone()), told));
        let secrets = self.pages.secrets.iter().flat_map(Secrets::fields);
        let fields = fields
            .chain(reply)
            .chain(ssh)
            .chain(sandboxes)
            .chain(personal)
            .chain(secrets);
        fields.chain(setup).chain(report).collect()
    }
}

/// What crosses to a native app: only what differs from what it was last
/// handed, applied in order.
#[expect(clippy::large_enum_variant, reason = "made, carried and drawn once")]
#[derive(Clone, Debug, PartialEq)]
pub enum ScreenMoved<F, P> {
    /// The whole screen but its chats, for a copy that holds nothing: a
    /// native app has no empty frame of its own to bring level.
    Whole(F, NativePages),
    Frame(P),
    Shared(SharedMoved),
}

/// What moved of what native code reads on every phone. The pages, which are
/// drawn from the screen itself, need none of it.
#[expect(clippy::large_enum_variant, reason = "made, carried and drawn once")]
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SharedMoved {
    Page(PagePart),
    Agents(AgentsMoved),
    /// A chat come on screen, with no rows yet.
    Opened(ChatId, NativeChat),
    Closed(ChatId),
    Chat(ChatId, ChatPart),
    Rows(ChatId, FeedMoved),
}

/// What a native app holds of a screen.
#[derive(Debug, PartialEq)]
pub struct NativeCopy<F> {
    pub frame: F,
    pub pages: NativePages,
    pub agents: AgentRows,
    pub chats: BTreeMap<ChatId, (NativeChat, FeedRows)>,
}

impl<F: Parts + Clone + Default + PartialEq + std::fmt::Debug> Handed for Screen<F> {
    type Change = ScreenMoved<F, F::Part>;
    type Copy = NativeCopy<F>;

    fn since(&self, was: Option<&Self>) -> Vec<Self::Change> {
        let mut moved = Vec::new();
        let mut shared = Vec::new();
        if let Some(was) = was {
            let frame = self.frame.moved(&was.frame).into_iter();
            moved.extend(frame.map(ScreenMoved::Frame));
            let pages = self.pages.moved(&was.pages).into_iter();
            shared.extend(pages.map(SharedMoved::Page));
        } else {
            moved.push(ScreenMoved::Whole(self.frame.clone(), self.pages.native()));
        }
        let nobody = AgentRows::default();
        let were = was.map_or(&nobody, |was| &was.agents);
        if !were.is(&self.agents) {
            let moved = rows_moved(were, &self.agents);
            if !moved.is_empty() {
                shared.push(SharedMoved::Agents(moved));
            }
        }
        let closed = was.into_iter().flat_map(|was| was.chats.keys());
        let closed = closed.filter(|chat| !self.chats.contains_key(chat));
        shared.extend(closed.cloned().map(SharedMoved::Closed));
        let nothing = FeedRows::default();
        for (id, now) in &self.chats {
            let was = was.and_then(|was| was.chats.get(id));
            match was {
                None => shared.push(SharedMoved::Opened(id.clone(), now.parts.native())),
                Some(was) => {
                    let parts = now.parts.moved(&was.parts).into_iter();
                    shared.extend(parts.map(|part| SharedMoved::Chat(id.clone(), part)));
                }
            }
            let rows = was.map_or(&nothing, |was| &was.rows);
            if !rows.is(&now.rows) {
                let moved = rows_moved(rows, &now.rows);
                if !moved.is_empty() {
                    shared.push(SharedMoved::Rows(id.clone(), moved));
                }
            }
        }
        moved.extend(shared.into_iter().map(ScreenMoved::Shared));
        moved
    }

    fn apply(mut copy: Option<Self::Copy>, changes: Vec<Self::Change>) -> Option<Self::Copy> {
        for change in changes {
            let shared = match change {
                ScreenMoved::Whole(frame, pages) => {
                    copy = Some(NativeCopy {
                        frame,
                        pages,
                        agents: AgentRows::default(),
                        chats: BTreeMap::new(),
                    });
                    continue;
                }
                ScreenMoved::Frame(part) => {
                    copy.as_mut()?.frame.set(part);
                    continue;
                }
                ScreenMoved::Shared(shared) => shared,
            };
            let copy = copy.as_mut()?;
            match shared {
                SharedMoved::Page(part) => copy.pages.set(part),
                SharedMoved::Agents(moved) => {
                    let mut rows = (*copy.agents).clone();
                    move_rows(&mut rows, moved);
                    copy.agents = Shared::new(rows);
                }
                SharedMoved::Opened(id, parts) => {
                    copy.chats.insert(id, (parts, FeedRows::default()));
                }
                SharedMoved::Closed(id) => {
                    copy.chats.remove(&id);
                }
                SharedMoved::Chat(id, part) => copy.chats.get_mut(&id)?.0.set(part),
                SharedMoved::Rows(id, moved) => {
                    let (_, had) = copy.chats.get_mut(&id)?;
                    let mut rows = (**had).clone();
                    move_rows(&mut rows, moved);
                    *had = Shared::new(rows);
                }
            }
        }
        copy
    }

    fn keys(&self) -> Option<KeysWanted> {
        self.pages.keys.clone()
    }

    fn tally(changes: &[Self::Change]) -> Tally {
        let mut tally = Tally {
            changes: changes.len(),
            ..Tally::default()
        };
        for change in changes {
            let ScreenMoved::Shared(shared) = change else {
                continue;
            };
            tally += match shared {
                SharedMoved::Agents(moved) => moved.tally(),
                SharedMoved::Rows(_, moved) => moved.tally(),
                _ => Tally::default(),
            };
        }
        tally
    }

    fn fields(&self) -> Vec<(FieldId, Given)> {
        self.fields()
    }
}
