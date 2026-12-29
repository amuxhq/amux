//! The system's own bar over a page: what it says, and what can be done from
//! it. The app draws it, each system in its own way.

use app_core::accounts::{ProfileLine, Standing};
use app_core::devices::DeviceRow;
use app_core::files::{FileView, FilesOf, FolderView, Listing};
use app_core::fleet::{AgentMenu, NoAgents};
use app_core::kit::{self, ChatId};
use app_core::previews::PageKind;
use app_core::review::{ReviewAct, ReviewShown};
use app_core::terminals::{TerminalItem, TerminalState, TerminalsAct};
use app_core::{Act, ChatPane, DeviceLine, DevicePlace, Offline, Reach, Tool};
use app_phone::{PhoneIntent, PhonePage, PhonePlace, PhoneScreen, Tab};
use gui::el::Offer;
use ui_parts::said::{count_of, device, facts, offer, plural};
use ui_parts::{
    devices as of_devices, files as of_files, fleet, review as of_review, terminal as of_terminal,
};
use ui_state::{Attention, Composer, Waiting};

use crate::accounts::{to_sandboxes, to_secrets};
use crate::agents::from_frame;
use crate::does::Do;
use crate::look::{Look, System};
use crate::settings::called;
use crate::web::{WebNow, turn};
use crate::{HERE, InSheet, Now, in_sheet};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bar {
    pub title: String,
    pub under: Option<String>,
    /// What is under the title is a path, which says most at its end: where
    /// it is too long, its start goes.
    pub path: bool,
    /// Lines added and removed, said before what is `under` the title.
    pub changed: Option<[u32; 2]>,
    /// The title stands large at the top of the page until it is scrolled.
    pub large: bool,
    /// The system's own search field is in it, for the list of agents. It is
    /// out of sight until the page is pulled, or something is looked for.
    pub searches: bool,
    /// What the page does when it is pulled down from its beginning.
    pub pulls: Option<Pull>,
    /// What a press on the title does.
    pub opens: Option<Do>,
    /// What the way back leaves before the place itself.
    pub leaves: Option<Do>,
    /// Before the title, where there is no way back.
    pub start: Vec<Button>,
    pub end: Vec<Button>,
    /// Under the bar: the agent that started this one. Android's stands on the
    /// page, but an iPhone fades what the page has there.
    pub parent: Option<Parent>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parent {
    pub said: String,
    /// It or another of its family waits for the person.
    pub waits: bool,
    pub does: Offer<Do>,
}

impl Parent {
    pub fn of(chat: &ChatPane) -> Option<Self> {
        let parent = chat.card.as_ref()?.parent.as_ref()?;
        let card = &parent.card;
        Some(Self {
            said: format!("From {}", card.name),
            waits: [card.attention, card.family_attention].contains(&Attention::NeedsYou),
            does: offer(&parent.go),
        })
    }
}

/// What is on the page is read again.
#[derive(Clone, Debug, PartialEq)]
pub struct Pull {
    pub does: Do,
    /// It is being read, whoever asked for it.
    pub going: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub shows: Shows,
    pub name: String,
    pub does: Does,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shows {
    /// By its name in `apps/icons`.
    Icon(&'static str),
    Account(Person),
    /// Lines added and removed.
    Changed([u32; 2]),
}

/// Whom an account is of, for its picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub name: String,
    /// Empty where there is none.
    pub picture: String,
    pub signed_in: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    Press(Offer<Do>),
    /// In parts, with a line between them.
    Menu(Vec<Vec<Choice>>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub shows: Shows,
    pub name: String,
    pub more: Option<String>,
    pub ticked: bool,
    pub warns: bool,
    pub does: Offer<Do>,
}

fn button(icon: &'static str, name: &str, does: Offer<Do>) -> Option<Button> {
    let there = does != Offer::Hidden;
    there.then(|| Button {
        shows: Shows::Icon(icon),
        name: name.to_owned(),
        does: Does::Press(does),
    })
}

fn choice(icon: &'static str, name: &str, does: Offer<Do>) -> Choice {
    Choice {
        shows: Shows::Icon(icon),
        name: name.to_owned(),
        more: None,
        ticked: false,
        warns: false,
        does,
    }
}

impl Choice {
    fn warns(self) -> Self {
        Self {
            warns: true,
            ..self
        }
    }
}

/// What else there is to do, and nothing where there is nothing.
fn more(choices: impl IntoIterator<Item = Choice>) -> Option<Button> {
    let there = choices.into_iter().filter(|it| it.does != Offer::Hidden);
    let there: Vec<_> = there.collect();
    (!there.is_empty()).then(|| Button {
        shows: Shows::Icon("ellipsis"),
        name: "More".to_owned(),
        does: Does::Menu(vec![there]),
    })
}

fn pull(offer: &Offer<Do>, going: bool) -> Option<Pull> {
    let does = offer.ready()?.clone();
    Some(Pull { does, going })
}

fn titled(title: impl Into<String>) -> Bar {
    Bar {
        title: title.into(),
        ..Bar::default()
    }
}

/// The phone a bar is on.
pub struct On<'a> {
    pub look: &'a Look,
    pub now: &'a Now,
    /// As [`FromApp::searching`](crate::FromApp::searching).
    pub searching: bool,
    /// As [`FromApp::web`](crate::FromApp::web).
    pub web: WebNow,
}

/// The bar over a place, as the core has it now. The way back is the app's
/// to put there: it knows what it would go back to.
pub fn bar(screen: &PhoneScreen, place: &PhonePlace, on: &On) -> Bar {
    match place {
        PhonePlace::Tab(Tab::Agents) => agents(screen, on),
        PhonePlace::Tab(Tab::Devices) => devices(screen, on),
        PhonePlace::Device(host) => {
            let devices = screen.pages.devices.iter();
            let mut rows = devices.flat_map(|devices| &devices.rows);
            rows.find(|row| row.host == *host)
                .map_or_else(Bar::default, |row| one_device(row, on))
        }
        // It stands under the chat's own.
        PhonePlace::Card(_) => Bar::default(),
        PhonePlace::Page(page) => on_stack(screen, page, on),
        PhonePlace::Sheet(_) => {
            in_sheet(screen).map_or_else(Bar::default, |what| sheet(screen, &what))
        }
    }
}

fn agents(screen: &PhoneScreen, on: &On) -> Bar {
    let pages = &screen.pages;
    let list = pages.fleet.as_ref();
    let narrowed = list.is_some_and(|list| list.show_all != kit::Offer::Hidden);
    let any = narrowed || !matches!(list.map(|list| list.nothing), None | Some(Some(_)));
    let under = list.filter(|_| any).map(|list| match list.need_you {
        0 => "Nothing needs you".to_owned(),
        count => plural(count as usize, "needs you", "need you"),
    });
    // The core knows of a search once something is looked for.
    let leaves = (on.searching && !narrowed).then_some(Do::EndSearch(None));
    let search = match any && !on.searching && !narrowed {
        true => Offer::Ready(Do::Search),
        false => Offer::Hidden,
    };
    let search = button("search", "Search", search);
    let account = account(screen, on);
    let iphone = on.look.system == System::Iphone;
    let (start, end) = match iphone {
        true => (account, Vec::new()),
        false => (None, search.into_iter().chain(account).collect()),
    };
    Bar {
        under,
        large: true,
        searches: iphone && any,
        leaves,
        start: start.into_iter().collect(),
        end,
        ..titled("Agents")
    }
}

fn is_named(line: &ProfileLine) -> bool {
    line.standing != Standing::NoAccount
}

fn person(line: &ProfileLine) -> Shows {
    Shows::Account(Person {
        name: called(line).to_owned(),
        picture: line.picture_url.clone(),
        signed_in: line.standing != Standing::SignedOut,
    })
}

/// The account in front, and the way to the others: a menu of them on an
/// iPhone, and a sheet on Android.
fn account(screen: &PhoneScreen, on: &On) -> Option<Button> {
    let offers = &screen.frame.offers;
    let front = screen.pages.account.as_ref().map(|it| &it.account);
    let shows = front
        .filter(|line| is_named(line))
        .map_or(Shows::Icon("user"), person);
    let does = match on.look.system {
        System::Iphone => Does::Menu(accounts(screen)),
        System::Android => Does::Press(from_frame(&offers.accounts)),
    };
    Some(Button {
        shows,
        name: "Switch Account".to_owned(),
        does,
    })
    .filter(|it| it.does != Does::Press(Offer::Hidden))
}

fn accounts(screen: &PhoneScreen) -> Vec<Vec<Choice>> {
    let view = screen.pages.accounts.as_ref();
    let lines = view.map_or(&[][..], |view| &view.accounts);
    let named: Vec<_> = lines.iter().filter(|line| is_named(line)).collect();
    let add = match lines.iter().find(|line| line.in_front) {
        Some(front) if named.is_empty() => offer(&front.sign_in),
        _ => view.map_or(Offer::Hidden, |view| offer(&view.add)),
    };
    let add_name = match named.is_empty() {
        true => "Sign In",
        false => "Add Account",
    };
    let named = named.into_iter().map(|line| {
        let signed_out = line.standing == Standing::SignedOut;
        let under = match (signed_out, &line.seen) {
            (true, _) => "Signed out · tap to sign in".to_owned(),
            (false, Some(seen)) => count_of(seen.devices, "device"),
            (false, None) => line.email.clone(),
        };
        Choice {
            shows: person(line),
            more: Some(under).filter(|under| !under.is_empty()),
            ticked: line.in_front,
            ..choice(
                "",
                called(line),
                match signed_out {
                    true => offer(&line.sign_in),
                    false => offer(&line.switch),
                },
            )
        }
    });
    let nothing = screen.pages.fleet.as_ref().and_then(|it| it.nothing);
    let usage = match nothing {
        Some(NoAgents::None { paired: false }) => Offer::Hidden,
        _ => Offer::Ready(Do::Core(PhoneIntent::Open(PhonePage::Usage))),
    };
    let elsewhere = [
        choice("box", "Sandboxes", to_sandboxes(screen)),
        choice("lock", "Secrets", to_secrets(screen)),
        choice("usage", "Usage", usage),
        choice(
            "settings",
            "Settings",
            from_frame(&screen.frame.offers.settings),
        ),
    ];
    let parts = [
        named.collect(),
        vec![choice("plus", add_name, add)],
        elsewhere.into(),
    ];
    // The account in front is there though a press on it does nothing.
    let there = |choice: &Choice| choice.ticked || choice.does != Offer::Hidden;
    let parts = parts.map(|part: Vec<Choice>| part.into_iter().filter(there).collect::<Vec<_>>());
    parts.into_iter().filter(|part| !part.is_empty()).collect()
}

fn devices(screen: &PhoneScreen, on: &On) -> Bar {
    let Some(view) = &screen.pages.devices else {
        return Bar {
            large: true,
            ..titled("Devices")
        };
    };
    if on.look.system == System::Android
        && let Some(open) = &view.open
        && let Some(row) = view.rows.iter().find(|row| row.host == *open)
    {
        return one_device(row, on);
    }
    Bar {
        under: reachable(&view.rows),
        large: true,
        ..titled("Devices")
    }
}

/// "2 reachable · 1 needs Pro · 2 offline", and only what is so. One that
/// needs Pro is neither: it is there, and cannot be reached.
fn reachable(rows: &[DeviceRow]) -> Option<String> {
    let paired = || rows.iter().filter(|row| row.place == DevicePlace::Paired);
    // One being dialled as the app comes forward goes on being counted as
    // it was, not as lost for the moment that takes.
    let there = |row: &&DeviceRow| {
        matches!(row.reach, Reach::Online(_)) || row.line == DeviceLine::Connecting
    };
    let reached = paired().filter(there).count();
    let away = paired().filter(|row| row.line == DeviceLine::Away).count();
    let lost = paired().count().saturating_sub(reached + away);
    let some = |count: usize, said: String| (count > 0).then_some(said);
    let parts = [
        some(reached, format!("{reached} reachable")),
        some(away, plural(away, "needs Pro", "need Pro")),
        some(lost, format!("{lost} offline")),
    ];
    Some(facts(parts.into_iter().flatten())).filter(|said| !said.is_empty())
}

/// The page itself begins with what the device is called, on an iPhone and
/// where it is not paired yet.
fn one_device(row: &DeviceRow, on: &On) -> Bar {
    let paired = row.place == DevicePlace::Paired;
    match on.look.system {
        System::Android if paired => Bar {
            under: Some(of_devices::status(row, HERE, on.now)),
            ..titled(device(&row.name))
        },
        _ => Bar::default(),
    }
}

fn on_stack(screen: &PhoneScreen, page: &PhonePage, on: &On) -> Bar {
    match page {
        PhonePage::Chat(id) | PhonePage::Message(id) => {
            screen.chats.get(id).map_or_else(Bar::default, chat)
        }
        PhonePage::Tool(id, Tool::Review) => {
            let shown = screen.chats.get(id).and_then(|it| it.parts.review.as_ref());
            shown.map_or_else(|| titled("Review"), |shown| review(id, shown))
        }
        PhonePage::Tool(id, Tool::Terminal(view)) => {
            let chat = screen.chats.get(id);
            chat.map_or_else(Bar::default, |chat| terminal(id, chat, *view, on))
        }
        PhonePage::Tool(id, Tool::Page(page)) => {
            let chat = screen.chats.get(id);
            chat.map_or_else(Bar::default, |chat| web(chat, *page, on))
        }
        PhonePage::Tool(id, tool) => files(screen, &FilesOf::Agent(id.clone()), tool),
        PhonePage::DeviceFiles(of, tool) => files(screen, of, tool),
        PhonePage::Settled => titled("Settled"),
        PhonePage::Sandboxes => titled("Sandboxes"),
        // As with an account in Usage, the page over it is of it.
        PhonePage::OverSandboxes => {
            let page = screen.pages.sandboxes.as_ref();
            let personal = page.and_then(|page| Some(&page.personal_page.as_ref()?.title));
            let repository = page.and_then(|page| Some(&page.repository_page.as_ref()?.name));
            titled(personal.or(repository).map_or("Sandboxes", |title| title))
        }
        PhonePage::Secrets => titled("Secrets"),
        PhonePage::Usage => titled("Usage"),
        PhonePage::UsageAccount => {
            // The page itself is headed with whose it is.
            titled("Usage")
        }
        PhonePage::Settings => titled("Settings"),
        PhonePage::Pro => Bar::default(),
        PhonePage::NewAgent => new_agent(screen, Offer::Hidden),
    }
}

/// Where an agent works, or why it cannot be reached there.
fn works_on(chat: &ChatPane) -> Option<String> {
    let card = chat.agent.card.as_ref()?;
    let host = device(&card.host);
    let detached = chat.composer.mode == Composer::Waiting(Waiting::Detached);
    let how = match card.host_reach {
        Reach::Online(_) if detached => "out of reach",
        Reach::Online(_) => {
            let at = Some(&card.place_and_device).filter(|at| !at.is_empty());
            return Some(at.map_or(host, |at| at).to_owned());
        }
        Reach::Offline(Offline::Revoked) => "unpaired this phone",
        Reach::Offline(Offline::SignedOut) => "this phone is signed out",
        Reach::Away => "away on the free plan",
        Reach::Offline(Offline::Plain) => "away",
    };
    Some(facts([host.to_owned(), how.to_owned()]))
}

fn chat(chat: &ChatPane) -> Bar {
    let name = match &chat.agent.card {
        Some(card) => fleet::name(card),
        None => fleet::called(&chat.agent.name),
    };
    let card = chat.card.as_ref();
    let turn = card.map_or(Offer::Hidden, |card| offer(&card.turn));
    let changes = card.and_then(|card| {
        let changes = card.works_in.changes.as_ref()?;
        Some(Button {
            shows: Shows::Changed([changes.added, changes.removed]),
            name: format!(
                "{}, {} added, {} removed",
                plural(changes.files as usize, "file changed", "files changed"),
                changes.added,
                changes.removed
            ),
            does: Does::Press(offer(&card.works_in.review)),
        })
    });
    let terminal = chat.terminals.as_ref().map(|it| offer(&it.open));
    let menu = chat.agent.menu.as_ref();
    let first = [
        choice("info", "Overview", turn.clone()),
        choice("terminal", "Terminal", terminal.unwrap_or(Offer::Hidden)),
    ];
    let choices = first.into_iter().chain(menu.into_iter().flat_map(of_agent));
    Bar {
        under: works_on(chat),
        opens: turn.ready().cloned(),
        end: changes.into_iter().chain(more(choices)).collect(),
        parent: Parent::of(chat),
        ..titled(name)
    }
}

fn of_agent(menu: &AgentMenu) -> [Choice; 7] {
    [
        choice("pencil", "Rename", offer(&menu.rename)),
        choice("pin-off", "Unpin", offer(&menu.unpin)),
        choice("pin", "Pin", offer(&menu.pin)),
        choice("undo-2", "Cancel Settle", offer(&menu.cancel_settle)),
        choice("archive-restore", "Un-settle", offer(&menu.put_back)),
        choice("settled", "Settle", offer(&menu.settle)),
        choice("trash", "Delete Agent", offer(&menu.delete)).warns(),
    ]
}

/// The other terminals of the chat's folder are a press away from each.
fn terminal(id: &ChatId, chat: &ChatPane, view: u64, on: &On) -> Bar {
    let Some(terminals) = &chat.terminals else {
        return titled("Terminal");
    };
    let named = |it: &TerminalItem| match &*it.name {
        "" => "Terminal".to_owned(),
        name => name.to_owned(),
    };
    let tab = terminals.tabs.iter().find(|tab| tab.view == view);
    let shell = tab.and_then(|tab| tab.shell.as_ref());
    let shown = terminals.screen.as_ref().filter(|it| it.view == view);
    let state = shown.map(|it| &it.state).or(tab.map(|tab| &tab.state));
    let under = match state {
        Some(TerminalState::Ended { .. }) => None,
        Some(TerminalState::Lost) => Some(of_terminal::RECONNECTING.to_owned()),
        _ if shown.is_some_and(|it| it.unsent) => Some(of_terminal::UNSENT.to_owned()),
        _ => None,
    };
    let folder = shell.map(|shell| fleet::folder(&shell.cwd));
    let shells = terminals.shells.iter().map(|it| Choice {
        more: Some(fleet::folder(&it.cwd)).filter(|folder| !folder.is_empty()),
        ticked: it.tab == Some(view),
        ..choice("terminal", &named(it), offer(&it.show))
    });
    let new = choice("plus", "New Terminal", offer(&terminals.new));
    let parts = [shells.collect(), vec![new]];
    let all = Button {
        shows: Shows::Icon("list"),
        name: "Terminals".to_owned(),
        does: Does::Menu(
            parts
                .into_iter()
                .filter(|it: &Vec<_>| !it.is_empty())
                .collect(),
        ),
    };
    let choices = shown.map(|it| {
        // A keyboard on an iPhone has the system's own way to paste.
        let live = matches!(it.state, TerminalState::Live);
        let paste = match live && on.look.system == System::Android {
            true => Offer::Ready(Do::Paste),
            false => Offer::Hidden,
        };
        // What the core offers gives it a name: a person types that first.
        let rename = match offer(&it.rename) {
            Offer::Ready(_) => {
                let asks = TerminalsAct::AskName { view };
                Offer::Ready(Act::Terminals(id.clone(), asks).into())
            }
            not => not,
        };
        [
            choice("clipboard-list", "Paste", paste),
            choice(
                "message-square-text",
                "Send Screen to Chat",
                offer(&it.send_screen),
            ),
            choice("pencil", "Rename", rename),
            choice("x", "Close", offer(&it.close)),
            choice("stop", "End Terminal", offer(&it.end)).warns(),
        ]
    });
    Bar {
        path: under.is_none(),
        under: under.or(folder).filter(|it| !it.is_empty()),
        end: [all]
            .into_iter()
            .chain(more(choices.into_iter().flatten()))
            .collect(),
        ..titled(shell.map_or("Terminal".to_owned(), named))
    }
}

/// Where it is stands on the page, in a field. On an iPhone there are no
/// buttons under a page, and what turns its pages is here.
fn web(chat: &ChatPane, page: u64, on: &On) -> Bar {
    let previews = chat.previews.iter();
    let Some(view) = previews.flat_map(|it| &it.pages).find(|it| it.id == page) else {
        return titled("Web Page");
    };
    let host = chat.agent.card.as_ref().map(|card| &*card.host);
    let (title, host) = match &view.kind {
        PageKind::Preview { label, device, .. } => (&**label, Some(&**device)),
        PageKind::File { .. } => (&*view.address, host),
    };
    let host = host.map_or("", device).to_owned();
    // The page's own name has come once it has loaded.
    let (title, under) = match &on.web.title {
        Some(own) => (&**own, facts([title.to_owned(), host])),
        None if title.is_empty() => ("Web Page", host),
        None => (title, host),
    };
    let reload = offer(&view.reload);
    let copies = choice("copy", "Copy Address", offer(&view.copy_address));
    let (first, choices) = match on.look.system {
        System::Android => (None, vec![copies]),
        System::Iphone => {
            let back = choice("arrow-left", "Back", turn(&on.web, false));
            let forward = choice("arrow-right", "Forward", turn(&on.web, true));
            let first = button("refresh-cw", "Reload", reload);
            (first, vec![back, forward, copies])
        }
    };
    Bar {
        under: Some(under).filter(|under| !under.is_empty()),
        end: first.into_iter().chain(more(choices)).collect(),
        ..titled(title)
    }
}

fn review(id: &ChatId, shown: &ReviewShown) -> Bar {
    if let Some(round) = &shown.round {
        return titled(of_review::round(round.number));
    }
    let Some(page) = &shown.page else {
        return titled("Review");
    };
    let Some(header) = &page.header else {
        return titled("Review");
    };
    let choices = [
        choice("refresh-cw", "Refresh", offer(&page.refresh)),
        choice("trash", "Discard Drafts", offer(&shown.discard)).warns(),
        choice("rotate-ccw", "Start Over", offer(&page.start_over)).warns(),
    ];
    // It cannot be asked for once more while it goes.
    let going = matches!(page.refresh, app_core::Offer::Disabled(_));
    let does = Act::Review(id.clone(), ReviewAct::Refresh).into();
    let map = Act::Review(id.clone(), ReviewAct::Map(true));
    let map = button("list", "Changes", Offer::Ready(map.into()));
    Bar {
        under: Some(facts([
            of_review::against(header),
            // With nothing changed there is nothing to have read.
            if header.files > 0 {
                of_review::read(header)
            } else {
                String::new()
            },
        ])),
        end: map.into_iter().chain(more(choices)).collect(),
        pulls: Some(Pull { does, going }),
        ..titled("Review")
    }
}

fn files(screen: &PhoneScreen, of: &FilesOf, tool: &Tool) -> Bar {
    let pane = screen.files.get(of);
    let on = crate::files::on(screen, of).to_owned();
    match tool {
        Tool::File(id) => {
            let open = pane.and_then(|pane| pane.open.iter().find(|file| file.id == *id));
            open.map_or_else(Bar::default, |open| file(open, on))
        }
        Tool::Folder(path) => {
            let at = Listing::Folder(path.clone());
            let folder = pane.and_then(|pane| pane.folders.iter().find(|it| it.at == at));
            let refresh = pane.map(|pane| offer(&pane.refresh.press));
            let refresh = refresh.unwrap_or(Offer::Hidden);
            let going = pane.is_some_and(|pane| pane.refresh.going);
            Bar {
                pulls: pull(&refresh, going),
                ..of_folder(folder, refresh, on)
            }
        }
        _ => Bar::default(),
    }
}

fn file(file: &FileView, on: String) -> Bar {
    let review = button("review", "Show in Review", offer(&file.show_change));
    let share = offer(&file.share);
    // One of them stands in the bar, and the other among the rest.
    let (first, rest) = match review {
        Some(review) => (Some(review), share),
        None => (button("share", "Share", share), Offer::Hidden),
    };
    let choices = [
        choice("search", of_files::FIND, offer(&file.find)),
        choice("refresh-cw", "Refresh", offer(&file.again)),
        copies(&file.path),
        choice("share", "Share", rest),
    ];
    Bar {
        under: Some(on),
        changed: file.changed.as_ref().map(|it| [it.added, it.removed]),
        end: first.into_iter().chain(more(choices)).collect(),
        pulls: pull(&offer(&file.again), file.reading),
        ..titled(file.name.clone())
    }
}

fn copies(path: &str) -> Choice {
    choice("copy", "Copy Path", Offer::Ready(Do::Copy(path.to_owned())))
}

fn folder_named(name: &str) -> &str {
    match name {
        "" => "Files",
        "~" => "Home",
        name => name,
    }
}

fn of_folder(folder: Option<&FolderView>, refresh: Offer<Do>, on: String) -> Bar {
    let choices = folder.map(|folder| {
        [
            choice("plus", of_files::NEW_AGENT, offer(&folder.new_agent)),
            choice("refresh-cw", "Refresh", refresh),
            copies(&folder.path),
        ]
    });
    Bar {
        under: Some(on),
        end: more(choices.into_iter().flatten()).into_iter().collect(),
        ..titled(folder.map_or("Files", |it| folder_named(&it.name)))
    }
}

/// `shuts` is there where nothing goes back from it.
fn new_agent(screen: &PhoneScreen, shuts: Offer<Do>) -> Bar {
    let view = screen.pages.new_agent.as_ref();
    let from = view.and_then(|view| view.start_from.as_ref());
    if let Some(from) = from.filter(|from| from.open) {
        return Bar {
            start: button("chevron-left", "Back", offer(&from.turn))
                .into_iter()
                .collect(),
            ..titled("Start From")
        };
    }
    let sandbox = view.and_then(|view| view.sandbox.as_ref());
    if let Some(sandbox) = sandbox.filter(|sandbox| sandbox.choose.open) {
        return Bar {
            start: button("chevron-left", "Back", offer(&sandbox.choose.turn))
                .into_iter()
                .collect(),
            ..titled("Repository")
        };
    }
    let Some((view, folders)) = view.and_then(|view| Some((view, view.folders.as_ref()?))) else {
        return Bar {
            start: button("x", "Cancel", shuts).into_iter().collect(),
            ..titled("New Agent")
        };
    };
    let inside = folders.inside.as_ref();
    let on = view.devices.iter().find(|device| device.chosen);
    Bar {
        under: on.map(|on| device(&on.name).to_owned()),
        start: button("chevron-left", "Back", offer(&folders.up))
            .into_iter()
            .collect(),
        end: button("x", "Cancel", offer(&folders.close))
            .into_iter()
            .collect(),
        ..titled(inside.map_or("Folder", |it| folder_named(&it.name)))
    }
}

/// A question has its answers on it. What was only opened has its way out in
/// the bar.
fn sheet(screen: &PhoneScreen, what: &InSheet) -> Bar {
    let shuts = crate::shuts(screen, what);
    let shut = |name| button("x", name, shuts.clone());
    match what {
        InSheet::NewAgent => new_agent(screen, shuts),
        InSheet::Settings => Bar {
            end: shut("Close").into_iter().collect(),
            ..titled("Settings")
        },
        InSheet::Accounts(_) => titled("Accounts"),
        InSheet::Map(..) => Bar {
            end: shut("Close").into_iter().collect(),
            ..titled("Files")
        },
        InSheet::Pairing(_) => Bar {
            start: shut("Cancel").into_iter().collect(),
            ..titled("Pair a Device")
        },
        InSheet::Report(..) => Bar {
            start: shut("Cancel").into_iter().collect(),
            ..titled("Report a Problem")
        },
        InSheet::RunsOn(..) => Bar {
            end: shut("Close").into_iter().collect(),
            ..titled("Agent settings")
        },
        InSheet::Offer(_)
        | InSheet::Ask(_)
        | InSheet::Typed(_)
        | InSheet::Unpair(_)
        | InSheet::Replace(_)
        | InSheet::Sandbox(..)
        | InSheet::Secret(..)
        | InSheet::Leaving(_)
        | InSheet::Redeem(_) => Bar::default(),
    }
}
