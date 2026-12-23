use wire::{TerminalState as Running, TerminalSummary};

use super::keys::KeyRow;
use super::rules::offered;
use super::{
    Link, TerminalControlKey, TerminalCursorView, TerminalHeld, TerminalLine, TerminalLines,
    TerminalLinkKind, TerminalProblem, TerminalRowKey, Terminals, TerminalsAct, TerminalsProblem,
    View,
};
use crate::act::{Act, Offer, Why};
use crate::kit::{ChatId, Given, Have, Told};

/// The terminals of a chat's folder, and this app's views of them.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TerminalsView {
    /// "Terminal": the one used last, or a new one.
    pub open: Offer,
    pub new: Offer,
    /// Every shell of the folder, for every agent working in it, from any
    /// device.
    pub shells: Vec<TerminalItem>,
    /// This app's views, oldest first.
    pub tabs: Vec<TerminalTab>,
    /// The view on screen.
    pub screen: Option<TerminalScreenView>,
    /// Something asked that did not happen.
    pub problem: Option<TerminalsProblem>,
    pub dismiss: Offer,
    pub naming: Option<NameAsk>,
}

/// A shell, as a list shows it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TerminalItem {
    pub id: String,
    /// The name it was given, else the command running, else its folder.
    pub name: String,
    pub state: TerminalRunState,
    /// The command running, or the last one run.
    pub command: String,
    pub exit_code: Option<i32>,
    pub last_line: String,
    pub cwd: String,
    /// How many views have it open, on any device.
    pub views: u32,
    pub running_since_ms: u64,
    pub used_at_ms: u64,
    /// This app's view of it, which has a tab, if it has one.
    pub tab: Option<u64>,
    pub show: Offer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalRunState {
    /// At its prompt, waiting.
    Prompt,
    Running,
    Exited,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TerminalTab {
    pub view: u64,
    /// Its shell, once known.
    pub shell: Option<TerminalItem>,
    pub state: TerminalState,
    pub close: Offer,
}

/// How a view stands.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalState {
    /// Its shell is being made.
    Making,
    /// On its way: the screen it was left with shows, undimmed.
    Coming,
    Live,
    /// Out of reach: the screen it was left with shows, dimmed, and it
    /// connects again by itself.
    Lost,
    /// Its shell ended. The screen it was left with stays, since it alone
    /// may say why.
    Ended {
        exit_code: Option<i32>,
    },
    /// Its shell could not be made.
    Failed {
        why: TerminalProblem,
    },
}

/// The view on screen, but for its lines, which follow on their own.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TerminalScreenView {
    pub view: u64,
    pub state: TerminalState,
    pub cols: u32,
    pub rows: u32,
    pub cursor: Option<TerminalCursorView>,
    pub title: String,
    /// A full-screen program runs.
    pub alt_screen: bool,
    pub mouse: bool,
    /// What is typed is not shown.
    pub password: bool,
    pub sized: TerminalSized,
    /// How many views have it open, on any device.
    pub views: u32,
    /// Rows of history above the screen.
    pub scrollback: u64,
    /// The history read back to, as far as it is here.
    pub history: Vec<TerminalLine>,
    /// The phones' key row: a shell's keys, or a full-screen program's.
    pub keys: Vec<TerminalRowKey>,
    pub control: TerminalControlKey,
    /// What was typed last was dropped: the device did not answer.
    pub unsent: bool,
    /// How far ← and → move the cursor in the command being typed, before
    /// it and after it.
    pub cursor_room: Option<CursorRoom>,
    /// Whether it takes the keyboard as it comes up: not over a command
    /// running, which is there to be watched.
    pub keyboard: bool,
    pub paste: Option<PasteAsk>,
    /// What the last long press found.
    pub held: Option<TerminalHeld>,
    pub end: Offer,
    pub ending: Option<EndAsk>,
    pub rename: Offer,
    pub send_screen: Offer,
    pub new: Offer,
    pub try_again: Offer,
    pub close: Offer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CursorRoom {
    pub before: u32,
    pub after: u32,
}

/// Whose size the shell has.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum TerminalSized {
    Here,
    /// Another device's: one press takes it back.
    For {
        device: String,
        take: Offer,
    },
}

/// Several lines pasted at a program that would run each as it comes.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PasteAsk {
    pub lines: u32,
    pub paste: Offer,
    pub keep: Offer,
}

/// End chosen while a command runs.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EndAsk {
    pub command: String,
    pub end: Offer,
    pub keep: Offer,
}

/// A new name for a terminal, as it is written.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NameAsk {
    pub view: u64,
    pub name: Given,
    pub rename: Offer,
    pub cancel: Offer,
}

impl Terminals {
    /// The web addresses on the screens of those where a command runs, the
    /// newest first: one it serves is among them, and one that has ended
    /// serves nothing.
    pub fn printed(&self, chat: &ChatId, told: &Told) -> Vec<String> {
        let shells = told.terminals(chat).newest();
        let shells = shells.map(|list| list.terminals.as_slice());
        let views = self.views.values().rev().filter(|view| {
            let summary = view.summary(shells);
            summary.is_some_and(|it| it.state() == Running::Running)
        });
        let links = views.flat_map(|view| view.screen.links.iter().rev().flatten());
        let links = links.filter(|link| link.kind == TerminalLinkKind::Url);
        links.map(|link| link.target.clone()).collect()
    }

    pub fn view(&self, chat: &ChatId, told: &Told) -> Option<TerminalsView> {
        let act = |act| Offer::Ready(Act::Terminals(chat.clone(), act));
        let list = told.terminals(chat);
        let start = |act: TerminalsAct| match &list {
            Have::Off | Have::Loading => Offer::Hidden,
            Have::Failed(why) if why.unknown_there() => Offer::Disabled(Why::NoTerminals),
            Have::Failed(_) => Offer::Disabled(Why::OutOfReach),
            Have::Have(_) | Have::Reconnecting(_) => {
                Offer::Ready(Act::Terminals(chat.clone(), act))
            }
        };
        let shells = told.terminals(chat).newest();
        let shells = shells.map(|list| list.terminals.as_slice());
        let item = |summary: &TerminalSummary| {
            let id = super::terminal_id_text(&summary.id);
            let show = TerminalsAct::Show {
                terminal: id.clone(),
            };
            let mut views = self.views.iter();
            let tab = views.find(|(_, view)| view.terminal.as_deref() == Some(id.as_str()));
            item(summary, tab.map(|(id, _)| *id), act(show))
        };
        let tabs = self.views.iter().map(|(id, view)| TerminalTab {
            view: *id,
            shell: view.summary(shells).map(item),
            state: view.state(),
            close: act(TerminalsAct::Close { view: *id }),
        });
        let on_screen = self.views.iter().find(|(_, view)| view.shown);
        let screen = on_screen.map(|(id, view)| {
            let offers = Offers {
                chat,
                view: *id,
                live: matches!(view.link, Link::Attached { open: true, .. }),
                lives: view.terminal.is_some() && !view.gone && view.exited.is_none(),
                offered: offered(chat, told),
            };
            view.screen_view(&offers)
        });
        Some(TerminalsView {
            open: start(TerminalsAct::Open),
            new: start(TerminalsAct::New),
            shells: shells.into_iter().flatten().map(item).collect(),
            tabs: tabs.collect(),
            screen,
            problem: self.problem.clone(),
            dismiss: match self.problem {
                Some(_) => act(TerminalsAct::Dismiss),
                None => Offer::Hidden,
            },
            naming: self.naming.as_ref().map(|(view, name)| NameAsk {
                view: *view,
                name: name.given(),
                rename: act(TerminalsAct::Rename {
                    view: *view,
                    name: name.words().text.trim().to_owned(),
                }),
                cancel: act(TerminalsAct::KeepName),
            }),
        })
    }

    /// What the shell of a view is called, once that is known.
    pub fn name(&self, chat: &ChatId, view: u64, told: &Told) -> Option<String> {
        let shells = told.terminals(chat).newest();
        let shells = shells.map(|list| list.terminals.as_slice());
        let summary = self.views.get(&view)?.summary(shells)?;
        Some(summary.name.clone())
    }

    /// The lines of the view on screen: what it was left with, while it is
    /// not connected.
    pub fn lines(&self) -> TerminalLines {
        let on_screen = self.views.values().find(|view| view.shown);
        on_screen
            .map(|view| view.screen.lines.clone())
            .unwrap_or_default()
    }
}

struct Offers<'a> {
    chat: &'a ChatId,
    view: u64,
    /// The device answers on its connection.
    live: bool,
    /// Its shell is there to be asked about.
    lives: bool,
    offered: bool,
}

impl Offers<'_> {
    fn ready(&self, act: TerminalsAct) -> Offer {
        Offer::Ready(Act::Terminals(self.chat.clone(), act))
    }

    fn when(&self, ready: bool, act: TerminalsAct) -> Offer {
        match ready {
            true => self.ready(act),
            false => Offer::Hidden,
        }
    }
}

impl View {
    /// Its shell as the device lists it, else as the view was last told.
    fn summary<'a>(&'a self, shells: Option<&'a [TerminalSummary]>) -> Option<&'a TerminalSummary> {
        let mut shells = shells.into_iter().flatten();
        let listed = shells.find(|summary| {
            self.terminal.as_deref() == Some(super::terminal_id_text(&summary.id).as_str())
        });
        listed.or(self.screen.framed.then_some(&self.screen.summary))
    }

    fn state(&self) -> TerminalState {
        if let Some(why) = &self.failed {
            return TerminalState::Failed { why: why.clone() };
        }
        if self.gone || self.exited.is_some() {
            let exit_code = self.exited.flatten().filter(|code| !super::stopped(*code));
            return TerminalState::Ended { exit_code };
        }
        match &self.link {
            Link::Attached { open: true, .. } => TerminalState::Live,
            _ if self.terminal.is_none() => TerminalState::Making,
            _ if self.lost => TerminalState::Lost,
            _ => TerminalState::Coming,
        }
    }

    fn screen_view(&self, of: &Offers<'_>) -> TerminalScreenView {
        let view = of.view;
        let screen = &self.screen;
        let state = self.state();
        let ended = matches!(state, TerminalState::Ended { .. });
        let sized = match screen.view.sized_here || screen.view.sized_for.is_empty() {
            true => TerminalSized::Here,
            false => TerminalSized::For {
                device: screen.view.sized_for.clone(),
                // Pressing it while nothing reaches the device would do
                // nothing.
                take: of.when(of.live, TerminalsAct::Raise { view }),
            },
        };
        let history = match self.reading {
            Some((first, count)) => screen.history_lines(first, count),
            None => Vec::new(),
        };
        let running = screen.summary.state == Running::Running as i32;
        TerminalScreenView {
            view,
            state,
            cols: screen.cols,
            rows: screen.rows,
            cursor: screen.cursor_view(),
            title: screen.title.clone(),
            alt_screen: screen.modes.alt_screen,
            mouse: screen.modes.mouse,
            password: screen.modes.password,
            sized,
            views: screen.view.views,
            scrollback: screen.scrollback,
            history,
            keys: KeyRow::keys(screen.modes.alt_screen),
            control: match ended {
                true => TerminalControlKey::Off,
                false => self.keys.control,
            },
            unsent: self.unsent,
            cursor_room: screen
                .cursor_room()
                .map(|(before, after)| CursorRoom { before, after }),
            keyboard: !running,
            paste: self.pasting.as_ref().map(|text| PasteAsk {
                lines: text.lines().count() as u32,
                paste: of.ready(TerminalsAct::PasteAnyway { view }),
                keep: of.ready(TerminalsAct::KeepPaste { view }),
            }),
            held: self.held,
            end: of.when(of.lives, TerminalsAct::End { view }),
            ending: self.ending.then(|| EndAsk {
                command: screen.summary.command.clone(),
                end: of.ready(TerminalsAct::EndAnyway { view }),
                keep: of.ready(TerminalsAct::KeepRunning { view }),
            }),
            rename: of.when(
                of.lives,
                TerminalsAct::Rename {
                    view,
                    name: screen.summary.name.clone(),
                },
            ),
            send_screen: of.when(
                of.lives,
                TerminalsAct::Send {
                    view,
                    of: super::TerminalCaptureOf::Screen,
                },
            ),
            new: of.when(ended && of.offered, TerminalsAct::New),
            try_again: of.when(self.failed.is_some(), TerminalsAct::TryAgain { view }),
            close: of.ready(TerminalsAct::Close { view }),
        }
    }
}

fn item(summary: &TerminalSummary, tab: Option<u64>, show: Offer) -> TerminalItem {
    TerminalItem {
        id: super::terminal_id_text(&summary.id),
        name: summary.name.clone(),
        state: match Running::try_from(summary.state).unwrap_or(Running::Prompt) {
            Running::Running => TerminalRunState::Running,
            Running::Exited => TerminalRunState::Exited,
            _ => TerminalRunState::Prompt,
        },
        command: summary.command.clone(),
        exit_code: summary.exit_code.filter(|code| !super::stopped(*code)),
        last_line: summary.last_line.clone(),
        cwd: summary.cwd.clone(),
        views: summary.views,
        running_since_ms: summary.running_since_ms.max(0) as u64,
        used_at_ms: summary.used_at_ms.max(0) as u64,
        tab,
        show,
    }
}
