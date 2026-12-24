//! What every app's screen is made of beside its own frame: the pages of
//! the profile in front, and the chats that are open.
//!
//! Each is a set of parts, and a native app is handed a part only when it
//! differs from the one it holds.

use std::collections::BTreeMap;

use crate::accounts::{AccountView, AccountsView, LeavingQuestion};
use crate::act::{FieldId, Gone};
use crate::asks::AsksView;
use crate::buying::ProView;
use crate::card::CardView;
use crate::composer::ComposerView;
use crate::crashes::CrashesView;
use crate::devices::{DevicesAround, DevicesView};
use crate::feed::{BytesView, FeedMoved, FeedRows, FeedView, RulerView};
use crate::files::{FilesOf, FilesPane, FilesPart, FilesParts, FolderRows, FoldersMoved, Listing};
use crate::fleet::{AgentListView, AgentQuestion, AgentRows, AgentView, AgentsMoved, AgentsView};
use crate::kit::{ChatId, Given, Handed, KeysWanted, Parts, Shared, Tally, move_rows, rows_moved};
use crate::network::NetworkView;
use crate::new_agent::{NewAgentView, UnsureStart};
use crate::notifications::NotificationsView;
use crate::parts;
use crate::previews::PreviewsView;
use crate::reports::{ExportView, ReportView};
use crate::review::{ReviewMap, ReviewMoved, ReviewRows, ReviewShown};
use crate::settings::{AppearanceView, SettingsPage};
use crate::setup::{SetupScreen, SetupView};
use crate::terminals::{TerminalLines, TerminalLinesMoved, TerminalsView};
use crate::updates::UpdateView;
use crate::usage::UsagePage;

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
    #[derive(Default, uniffi::Record)]
    Pages by #[derive(uniffi::Enum)] PagePart {
        /// The list of agents but its rows, which follow on their own.
        fleet: Fleet(Option<AgentListView>),
        new_agent: NewAgent(Option<NewAgentView>),
        devices: Devices(Option<DevicesView>),
        setup: Setup(Option<SetupView>),
        usage: Usage(Option<UsagePage>),
        accounts: Accounts(Option<AccountsView>),
        settings: Settings(Option<SettingsPage>),
        /// How a phone is drawn, wherever the person is; absent on a
        /// computer, which follows its system.
        appearance: Appearance(Option<AppearanceView>),
        pro: Pro(Option<ProView>),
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
        /// On screen with the settings.
        export: Export(Option<ExportView>),
        /// On screen whenever another amux is in place of this one.
        update: Update(Option<UpdateView>),
        /// What a phone can see of the network it is on, wherever devices
        /// are found; absent on a computer.
        network: Network(Option<NetworkView>),
        /// Whether a phone may notify; absent on a computer.
        notifications: Notifications(Option<NotificationsView>),
        /// What should take the keyboard once it is on screen.
        keys: Keys(Option<KeysWanted>),
    }
}

parts! {
    /// A chat but its rows, which follow on their own.
    #[derive(uniffi::Record)]
    ChatParts by #[derive(uniffi::Enum)] ChatPart {
        feed: Feed(FeedView),
        ruler: Ruler(RulerView),
        agent: Agent(AgentView),
        /// Why it can no longer be served, if it cannot.
        gone: Gone(Option<Gone>),
        /// Nobody knows whether its agent was started.
        start: Start(Option<UnsureStart>),
        composer: Composer(ComposerView),
        asks: Asks(Option<AsksView>),
        card: Card(Option<CardView>),
        /// The changes of its agent but their rows, which follow on their own.
        review: Review(Option<ReviewShown>),
        review_map: ReviewMap(ReviewMap),
        terminals: Terminals(Option<TerminalsView>),
        previews: Previews(Option<PreviewsView>),
        /// The pictures' and files' bytes asked for: whether each is here.
        bytes: Bytes(Vec<BytesView>),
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
            .filter_map(|(id, chat)| Some((id, chat.asks.as_ref()?)));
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
        let fields = fields.chain(reply).chain(ssh);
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
    Whole(F, Pages),
    Frame(P),
    Shared(SharedMoved),
}

/// What moved of what every app shows.
#[expect(clippy::large_enum_variant, reason = "made, carried and drawn once")]
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SharedMoved {
    Page(PagePart),
    Agents(AgentsMoved),
    /// A chat come on screen, with no rows yet.
    Opened(ChatId, ChatParts),
    Closed(ChatId),
    Chat(ChatId, ChatPart),
    Rows(ChatId, FeedMoved),
    TerminalLines(ChatId, TerminalLinesMoved),
    ReviewRows(ChatId, ReviewMoved),
    /// Files come on screen, with no rows yet.
    FilesOpened(FilesOf, FilesParts),
    FilesClosed(FilesOf),
    Files(FilesOf, FilesPart),
    /// The rows of one folder; one left with none is no longer on screen.
    Folder(FilesOf, Listing, FoldersMoved),
}

impl<F: Parts + Clone + Default + PartialEq> Handed for Screen<F> {
    type Change = ScreenMoved<F, F::Part>;

    fn since(&self, was: Option<&Self>) -> Vec<Self::Change> {
        let mut moved = Vec::new();
        let mut shared = Vec::new();
        if let Some(was) = was {
            let frame = self.frame.moved(&was.frame).into_iter();
            moved.extend(frame.map(ScreenMoved::Frame));
            let pages = self.pages.moved(&was.pages).into_iter();
            shared.extend(pages.map(SharedMoved::Page));
        } else {
            moved.push(ScreenMoved::Whole(self.frame.clone(), self.pages.clone()));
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
        let no_lines = TerminalLines::default();
        for (id, now) in &self.chats {
            let was = was.and_then(|was| was.chats.get(id));
            match was {
                None => shared.push(SharedMoved::Opened(id.clone(), (*now.parts).clone())),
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
            let lines = was.map_or(&no_lines, |was| &was.terminal);
            if !lines.is(&now.terminal) {
                let moved = rows_moved(lines, &now.terminal);
                if !moved.is_empty() {
                    shared.push(SharedMoved::TerminalLines(id.clone(), moved));
                }
            }
            let review = was.map(|was| was.review.clone()).unwrap_or_default();
            if !review.is(&now.review) {
                let moved = now.review.since(&review);
                if !moved.is_empty() {
                    shared.push(SharedMoved::ReviewRows(id.clone(), moved));
                }
            }
        }
        files_since(&self.files, was.map(|was| &was.files), &mut shared);
        moved.extend(shared.into_iter().map(ScreenMoved::Shared));
        moved
    }

    fn apply(copy: Option<Self>, changes: Vec<Self::Change>) -> Option<Self> {
        let mut copy = copy.unwrap_or_default();
        for change in changes {
            match change {
                ScreenMoved::Whole(frame, pages) => {
                    copy = Self {
                        frame,
                        pages,
                        ..Self::default()
                    }
                }
                ScreenMoved::Frame(part) => copy.frame.set(part),
                ScreenMoved::Shared(SharedMoved::Page(part)) => copy.pages.set(part),
                ScreenMoved::Shared(SharedMoved::Agents(moved)) => {
                    let mut rows = (*copy.agents).clone();
                    move_rows(&mut rows, moved);
                    copy.agents = Shared::new(rows);
                }
                ScreenMoved::Shared(SharedMoved::Opened(id, parts)) => {
                    let (rows, terminal, review) = Default::default();
                    let pane = ChatPane {
                        rows,
                        terminal,
                        review,
                        parts: Box::new(parts),
                    };
                    copy.chats.insert(id, pane);
                }
                ScreenMoved::Shared(SharedMoved::Closed(id)) => {
                    copy.chats.remove(&id);
                }
                ScreenMoved::Shared(SharedMoved::Chat(id, part)) => {
                    copy.chats.get_mut(&id)?.parts.set(part);
                }
                ScreenMoved::Shared(SharedMoved::Rows(id, moved)) => {
                    let chat = copy.chats.get_mut(&id)?;
                    let mut rows = (*chat.rows).clone();
                    move_rows(&mut rows, moved);
                    chat.rows = Shared::new(rows);
                }
                ScreenMoved::Shared(SharedMoved::TerminalLines(id, moved)) => {
                    let chat = copy.chats.get_mut(&id)?;
                    let mut lines = (*chat.terminal).clone();
                    move_rows(&mut lines, moved);
                    chat.terminal = Shared::new(lines);
                }
                ScreenMoved::Shared(SharedMoved::ReviewRows(id, moved)) => {
                    let chat = copy.chats.get_mut(&id)?;
                    chat.review = chat.review.moved(moved);
                }
                ScreenMoved::Shared(SharedMoved::FilesOpened(of, parts)) => {
                    let rows = BTreeMap::new();
                    copy.files.insert(of, FilesPane { rows, parts });
                }
                ScreenMoved::Shared(SharedMoved::FilesClosed(of)) => {
                    copy.files.remove(&of);
                }
                ScreenMoved::Shared(SharedMoved::Files(of, part)) => {
                    copy.files.get_mut(&of)?.parts.set(part);
                }
                ScreenMoved::Shared(SharedMoved::Folder(of, at, moved)) => {
                    let lists = &mut copy.files.get_mut(&of)?.rows;
                    let mut rows = lists.remove(&at).map_or_else(Vec::new, |it| (*it).clone());
                    move_rows(&mut rows, moved);
                    if !rows.is_empty() {
                        lists.insert(at, Shared::new(rows));
                    }
                }
            }
        }
        Some(copy)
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
                SharedMoved::TerminalLines(_, moved) => moved.tally(),
                SharedMoved::ReviewRows(_, moved) => moved.tally(),
                SharedMoved::Folder(_, _, moved) => moved.tally(),
                SharedMoved::Chat(_, ChatPart::Bytes(_)) => Tally {
                    resources: 1,
                    ..Tally::default()
                },
                _ => Tally::default(),
            };
        }
        tally
    }

    fn fields(&self) -> Vec<(FieldId, Given)> {
        self.fields()
    }
}

/// What moved of the files on screen.
fn files_since(
    now: &BTreeMap<FilesOf, FilesPane>,
    was: Option<&BTreeMap<FilesOf, FilesPane>>,
    moved: &mut Vec<SharedMoved>,
) {
    let closed = was.into_iter().flat_map(BTreeMap::keys);
    let closed = closed.filter(|of| !now.contains_key(of));
    moved.extend(closed.cloned().map(SharedMoved::FilesClosed));
    let nothing = FolderRows::default();
    for (of, now) in now {
        let was = was.and_then(|was| was.get(of));
        match was {
            None => moved.push(SharedMoved::FilesOpened(of.clone(), now.parts.clone())),
            Some(was) => {
                let parts = now.parts.moved(&was.parts).into_iter();
                moved.extend(parts.map(|part| SharedMoved::Files(of.clone(), part)));
            }
        }
        let were = was.into_iter().flat_map(|was| was.rows.keys());
        let gone = were.filter(|at| !now.rows.contains_key(at));
        for at in now.rows.keys().chain(gone) {
            let had = was.and_then(|was| was.rows.get(at)).unwrap_or(&nothing);
            let has = now.rows.get(at).unwrap_or(&nothing);
            if !had.is(has) {
                let rows = rows_moved(had, has);
                if !rows.is_empty() {
                    moved.push(SharedMoved::Folder(of.clone(), at.clone(), rows));
                }
            }
        }
    }
}
