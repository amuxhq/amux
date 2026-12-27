use std::collections::BTreeSet;

use wire::attach_terminal_request::Of as Says;
use wire::attach_terminal_response::Of as Said;
use wire::{
    AttachTerminalRequest, CaptureTerminalRequest, CloseTerminalRequest, CreateTerminalRequest,
    EndTerminalRequest, ErrorCode, FollowTerminalsResponse, RenameTerminalRequest,
    TerminalAppearance, TerminalFetchRows, TerminalInput, TerminalKeyCode, TerminalMouse,
    TerminalMouseAction, TerminalMouseButton, TerminalOpen, TerminalRowRange, TerminalSize,
    TerminalState as Running, TerminalSummary, capture_terminal_request, terminal_input,
};

use super::keys::key_input;
use super::{
    Copying, Doing, Link, Patient, TerminalCaptureOf, TerminalCopyOf, TerminalHeld,
    TerminalLinkKind, TerminalPoint, TerminalProblem, TerminalSelection, Terminals, TerminalsAct,
    TerminalsDid, TerminalsNews, TerminalsProblem, View,
};
use crate::Tool;
use crate::kit::calls::{Change, Host};
use crate::kit::{
    AGAIN_MS, ChatId, Cx, Effect, Failure, Field, Follow, Ms, NotSent, RECONNECT_MS, Told, Words,
};

/// How long a view coming back has to be answered before its screen is
/// called lost and what was typed at it is dropped: as long as the screen
/// it was left with shows undimmed.
const LOST_MS: Ms = 1_000;
/// The first wait before a broken connection is made again, and the
/// longest it doubles to.
const FIRST_WAIT_MS: Ms = 100;
const LONGEST_WAIT_MS: Ms = 2_000;
/// How long a copy waits for the history it needs: all a terminal keeps is
/// a few megabytes.
const COPY_MS: Ms = 20_000;
/// History is fetched in pages of this many rows.
const PAGE: u64 = 200;

impl<R: Change<Host> + Clone> Patient<R>
where
    R::Answer: 'static,
{
    fn start(chat: &ChatId, request: R, cx: &mut Cx<'_>) -> Self {
        Self {
            call: Some(
                cx.host(&chat.profile, &chat.agent.host)
                    .change(request.clone()),
            ),
            request,
            again: None,
            until: cx.now + RECONNECT_MS,
        }
    }

    /// What became of it, once.
    fn landed(&mut self, chat: &ChatId, cx: &mut Cx<'_>) -> Option<Result<R::Answer, Failure>> {
        if let Some(at) = self.again {
            if cx.now < at {
                cx.wake(at);
                return None;
            }
            self.again = None;
            self.call = Some(
                cx.host(&chat.profile, &chat.agent.host)
                    .change(self.request.clone()),
            );
        }
        match cx.landed(&mut self.call)? {
            Err(Failure::NotSent(NotSent::Unreachable)) if cx.now + AGAIN_MS <= self.until => {
                let at = cx.now + AGAIN_MS;
                self.again = Some(at);
                cx.wake(at);
                None
            }
            landed => Some(landed),
        }
    }

    /// Nobody waits for it any more.
    fn let_go(self, cx: &mut Cx<'_>) {
        if let Some(call) = self.call {
            cx.let_go(call);
        }
    }
}

impl Patient<CreateTerminalRequest> {
    /// Its view was closed while the shell was being made: the shell is
    /// closed as the view would have closed it, once it is there. One not
    /// asked for yet is never made.
    fn close_when_made(self, chat: &ChatId, cx: &mut Cx<'_>) {
        let Some(call) = self.call else {
            return;
        };
        let chat = chat.clone();
        let folder = self.request.folder;
        cx.hand_over(call, move |made, cx| {
            if let Ok(made) = made
                && let Some(terminal) = made.terminal
            {
                let close = CloseTerminalRequest {
                    folder,
                    terminal_id: terminal.id,
                };
                let closing = cx.host(&chat.profile, &chat.agent.host).change(close);
                cx.let_go(closing);
            }
        });
    }
}

fn folder_of(cx: &Cx<'_>, chat: &ChatId) -> Option<String> {
    cx.told().terminal_folder(chat)
}

impl Terminals {
    /// `others` are the shells a view of another chat shows, which a close
    /// here leaves to it.
    pub fn act(
        &mut self,
        chat: &ChatId,
        act: TerminalsAct,
        others: &BTreeSet<String>,
        cx: &mut Cx<'_>,
    ) -> Vec<TerminalsNews> {
        let now = cx.now;
        let list = cx.told().terminals(chat).newest().cloned();
        let mut news = Vec::new();
        match act {
            TerminalsAct::Open => {
                let Some(list) = list else {
                    return news;
                };
                news.push(match used_last(&list) {
                    Some(id) => self.show(id),
                    None => self.add(None),
                });
            }
            TerminalsAct::New if list.is_some() => news.push(self.add(None)),
            TerminalsAct::Show { terminal } => news.push(self.show(terminal)),
            TerminalsAct::Close { view } => news.extend(self.close(chat, view, others, cx)),
            TerminalsAct::Dismiss => self.problem = None,
            TerminalsAct::End { view } | TerminalsAct::EndAnyway { view }
                if self.views.get(&view).is_some_and(View::lives) =>
            {
                let at = self.views.get_mut(&view).expect("it is there");
                let running = at.screen.summary.state == Running::Running as i32
                    || list.iter().flat_map(|list| &list.terminals).any(|summary| {
                        at.terminal.as_deref()
                            == Some(super::terminal_id_text(&summary.id).as_str())
                            && summary.state == Running::Running as i32
                    });
                if running && matches!(act, TerminalsAct::End { .. }) {
                    at.ending = true;
                } else {
                    at.ending = false;
                    let folder = at.folder.clone().or_else(|| folder_of(cx, chat));
                    let terminal_id =
                        super::terminal_id_bytes(at.terminal.as_deref().expect("it lives"));
                    if let Some(folder) = folder {
                        let end = EndTerminalRequest {
                            folder,
                            terminal_id,
                        };
                        self.doing.push(Doing::End(Patient::start(chat, end, cx)));
                    }
                }
            }
            TerminalsAct::AskName { view } if self.views.get(&view).is_some_and(View::lives) => {
                let mut name = Field::default();
                name.give(Words::plain(
                    self.name(chat, view, cx.told()).unwrap_or_default(),
                ));
                self.naming = Some((view, name));
            }
            TerminalsAct::Name(edit) => {
                if let Some((_, name)) = &mut self.naming {
                    name.edit(edit);
                }
            }
            TerminalsAct::KeepName => self.naming = None,
            TerminalsAct::Rename { view, name }
                if self.views.get(&view).is_some_and(View::lives) =>
            {
                self.naming = None;
                let folder = self.views[&view]
                    .folder
                    .clone()
                    .or_else(|| folder_of(cx, chat));
                if let Some(folder) = folder {
                    let rename = RenameTerminalRequest {
                        folder,
                        terminal_id: super::terminal_id_bytes(
                            self.views[&view].terminal.as_deref().expect("it lives"),
                        ),
                        name,
                    };
                    self.doing
                        .push(Doing::Rename(Patient::start(chat, rename, cx)));
                }
            }
            TerminalsAct::Send { view, of } if self.views.get(&view).is_some_and(View::lives) => {
                let folder = self.views[&view]
                    .folder
                    .clone()
                    .or_else(|| folder_of(cx, chat));
                if let Some(folder) = folder {
                    let what = match of {
                        TerminalCaptureOf::Command { row } => {
                            capture_terminal_request::What::CommandRow(row)
                        }
                        TerminalCaptureOf::Rows { first, last } => {
                            capture_terminal_request::What::Rows(TerminalRowRange { first, last })
                        }
                        TerminalCaptureOf::Screen => {
                            capture_terminal_request::What::Screen(wire::CaptureScreen {})
                        }
                    };
                    let capture = CaptureTerminalRequest {
                        folder,
                        terminal_id: super::terminal_id_bytes(
                            self.views[&view].terminal.as_deref().expect("it lives"),
                        ),
                        agent_id: chat.agent.agent.clone(),
                        what: Some(what),
                    };
                    self.doing
                        .push(Doing::Send(Patient::start(chat, capture, cx)));
                }
            }
            act => {
                if let Some(at) = view_of(&act).and_then(|view| self.views.get_mut(&view)) {
                    news.extend(at.act(act, now, cx));
                }
            }
        }
        news
    }

    /// A view of `terminal`: the one there is, else a new one.
    fn show(&mut self, terminal: String) -> TerminalsNews {
        let open = self.views.iter().find(|(_, view)| {
            view.terminal.as_ref() == Some(&terminal) && !view.gone && view.exited.is_none()
        });
        match open {
            Some((id, _)) => TerminalsNews::Shown(*id),
            None => self.add(Some(terminal)),
        }
    }

    /// A new view, of `terminal` or of a shell to be made for it.
    fn add(&mut self, terminal: Option<String>) -> TerminalsNews {
        self.last += 1;
        let view = View {
            terminal,
            ..View::default()
        };
        self.views.insert(self.last, view);
        TerminalsNews::Shown(self.last)
    }

    fn close(
        &mut self,
        chat: &ChatId,
        id: u64,
        others: &BTreeSet<String>,
        cx: &mut Cx<'_>,
    ) -> Option<TerminalsNews> {
        let view = self.views.remove(&id)?;
        let lives = view.lives();
        // Another chat's tab of the same shell keeps it: closing this one
        // only lets go of it.
        let shell = view
            .terminal
            .filter(|shell| lives && !others.contains(shell));
        match (view.link, shell) {
            (Link::Making(making), _) => making.close_when_made(chat, cx),
            // Said on the view itself, so the device hears it after
            // everything typed there, and from the view that is leaving.
            (
                Link::Attached {
                    mut stream,
                    open: true,
                },
                Some(_),
            ) => {
                cx.say(&mut stream, says(Says::Close(wire::TerminalClose {})));
                self.leaving.push(stream);
            }
            (_, Some(terminal)) => {
                if let Some(folder) = view.folder.or_else(|| folder_of(cx, chat)) {
                    let close = CloseTerminalRequest {
                        folder,
                        terminal_id: super::terminal_id_bytes(&terminal),
                    };
                    self.doing
                        .push(Doing::Close(Patient::start(chat, close, cx)));
                }
            }
            (_, None) => {}
        }
        Some(TerminalsNews::Gone(id))
    }

    /// Shells that could not be made are asked for again: their device can
    /// answer now.
    pub fn ask_again(&mut self) {
        for view in self.views.values_mut() {
            view.failed = None;
        }
    }

    pub fn settle(
        &mut self,
        chat: &ChatId,
        tools: &BTreeSet<Tool>,
        cx: &mut Cx<'_>,
    ) -> Vec<TerminalsNews> {
        if cx.interest(chat).session.open || self.holds() {
            cx.follow(Follow::Terminals(chat.clone()));
        }
        let mut news = Vec::new();
        let listed = match cx.told().terminals(chat) {
            crate::kit::Have::Have(list) => Some(list.clone()),
            _ => None,
        };
        let ids: Vec<u64> = self.views.keys().copied().collect();
        for id in ids {
            let view = self.views.get_mut(&id).expect("it is there");
            let shown = tools.contains(&Tool::Terminal(id));
            if view.settle(chat, shown, listed.as_ref(), cx) {
                self.views.remove(&id);
                news.push(TerminalsNews::Gone(id));
            }
        }
        // It has nothing left to be the name of.
        let views = &self.views;
        self.naming =
            (self.naming.take()).filter(|(view, _)| views.get(view).is_some_and(View::lives));
        for doing in std::mem::take(&mut self.doing) {
            let (did, landed) = match doing {
                Doing::Close(mut close) => match close.landed(chat, cx) {
                    // A close nobody heard in time leaves the shell running
                    // and listed, which ends nothing by mistake.
                    Some(_) => continue,
                    None => {
                        self.doing.push(Doing::Close(close));
                        continue;
                    }
                },
                Doing::End(mut end) => match end.landed(chat, cx) {
                    Some(landed) => (TerminalsDid::End, landed.map(|_| None)),
                    None => {
                        self.doing.push(Doing::End(end));
                        continue;
                    }
                },
                Doing::Rename(mut rename) => match rename.landed(chat, cx) {
                    Some(landed) => (TerminalsDid::Rename, landed.map(|_| None)),
                    None => {
                        self.doing.push(Doing::Rename(rename));
                        continue;
                    }
                },
                Doing::Send(mut send) => match send.landed(chat, cx) {
                    Some(landed) => (TerminalsDid::Send, landed.map(|got| got.attachment)),
                    None => {
                        self.doing.push(Doing::Send(send));
                        continue;
                    }
                },
            };
            match landed {
                Ok(captured) => news.extend(captured.map(Box::new).map(TerminalsNews::Captured)),
                Err(why) => {
                    let why = problem(&why);
                    self.problem = Some(TerminalsProblem { did, why });
                }
            }
        }
        self.leaving.retain_mut(|stream| {
            while cx.next_of(stream).is_some() {}
            cx.ended_of(stream).is_none()
        });
        for view in self.views.values_mut() {
            if let Some(why) = view.copy_failed.take() {
                self.problem = Some(TerminalsProblem {
                    did: TerminalsDid::Copy,
                    why,
                });
            }
        }
        news
    }

    /// A view open, or something asked of its device on its way: forgetting
    /// the chat would lose it.
    pub fn holds(&self) -> bool {
        !self.views.is_empty() || !self.doing.is_empty() || !self.leaving.is_empty()
    }

    /// The shells its views show.
    pub fn shells(&self) -> impl Iterator<Item = &String> {
        self.views
            .values()
            .filter_map(|view| view.terminal.as_ref())
    }

    /// The chat goes, its agent settled or deleted, and nobody looks at it:
    /// its views close as their × would close them, and nothing on its way
    /// is waited for.
    pub fn let_go(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let ids: Vec<u64> = self.views.keys().copied().collect();
        for id in ids {
            self.close(chat, id, &BTreeSet::new(), cx);
        }
        for doing in std::mem::take(&mut self.doing) {
            match doing {
                Doing::Close(call) => call.let_go(cx),
                Doing::End(call) => call.let_go(cx),
                Doing::Rename(call) => call.let_go(cx),
                Doing::Send(call) => call.let_go(cx),
            }
        }
        self.leaving.clear();
    }
}

impl View {
    /// Its shell is there to be asked about.
    fn lives(&self) -> bool {
        self.terminal.is_some() && !self.gone && self.exited.is_none()
    }

    fn act(&mut self, act: TerminalsAct, now: Ms, cx: &mut Cx<'_>) -> Option<TerminalsNews> {
        match act {
            TerminalsAct::Sized { cols, rows, .. } => {
                let size = TerminalSize { cols, rows };
                if self.size == Some(size) {
                    return None;
                }
                self.size = Some(size);
                // Carried once the device answers, and the next opening
                // asks for it anyway.
                if let Link::Attached { stream, .. } = &mut self.link {
                    cx.say(stream, says(Says::Resize(size)));
                }
            }
            TerminalsAct::Appearance { dark, .. } => {
                if self.dark == dark {
                    return None;
                }
                self.dark = dark;
                if let Link::Attached { stream, .. } = &mut self.link {
                    cx.say(stream, says(Says::Appearance(appearance(dark) as i32)));
                }
            }
            TerminalsAct::Key { press, .. } => {
                for input in self.keys.press(press) {
                    self.input(input, now, cx);
                }
            }
            TerminalsAct::RowKey { key, .. } => {
                if let Some(input) = self.keys.row_key(key) {
                    self.input(input, now, cx);
                }
            }
            TerminalsAct::Control { double, .. } => self.keys.tap_control(double),
            TerminalsAct::Paste { text, .. } => {
                // A program that does not take a paste whole runs each line
                // as it comes.
                if text.contains('\n') && !self.screen.modes.bracketed_paste {
                    self.pasting = Some(text);
                } else {
                    self.input(paste(text), now, cx);
                }
            }
            TerminalsAct::PasteAnyway { .. } => {
                if let Some(text) = self.pasting.take() {
                    self.input(paste(text), now, cx);
                }
            }
            TerminalsAct::KeepPaste { .. } => self.pasting = None,
            TerminalsAct::Tap { line, column, .. } => {
                let arrows = self.screen.arrows_to(line, column)?;
                let code = if arrows < 0 {
                    TerminalKeyCode::Left
                } else {
                    TerminalKeyCode::Right
                };
                for _ in 0..arrows.unsigned_abs() {
                    self.input(key_input(code, "", 0), now, cx);
                }
            }
            TerminalsAct::Hold { at, .. } => {
                let word = self.screen.word_at(at);
                self.held = Some(TerminalHeld {
                    at,
                    word: word.map(|(start, end)| TerminalSelection { start, end }),
                });
            }
            TerminalsAct::Wheel {
                up, line, column, ..
            } => {
                let modes = &self.screen.modes;
                if modes.mouse {
                    let button = if up {
                        TerminalMouseButton::WheelUp
                    } else {
                        TerminalMouseButton::WheelDown
                    };
                    let mouse = TerminalMouse {
                        action: TerminalMouseAction::Press as i32,
                        button: button as i32,
                        mods: 0,
                        col: column,
                        row: line,
                    };
                    let input = terminal_input::Of::Mouse(mouse);
                    self.input(TerminalInput { of: Some(input) }, now, cx);
                } else if modes.alt_screen {
                    // A pager that takes no mouse moves by its arrows.
                    let code = if up {
                        TerminalKeyCode::Up
                    } else {
                        TerminalKeyCode::Down
                    };
                    self.input(key_input(code, "", 0), now, cx);
                }
            }
            TerminalsAct::Focus { focused, .. } => {
                if let Link::Attached { stream, open: true } = &mut self.link {
                    let focus = terminal_input::Of::Focus(focused);
                    let input = TerminalInput { of: Some(focus) };
                    cx.say(stream, says(Says::Input(input)));
                }
            }
            TerminalsAct::Raise { .. } => {
                if let Link::Attached { stream, open: true } = &mut self.link {
                    cx.say(stream, says(Says::Raise(wire::TerminalRaise {})));
                }
            }
            TerminalsAct::Read { first, count, .. } => {
                self.reading = Some((first, count));
                self.fetch(first, count, cx);
            }
            TerminalsAct::Copy { of, .. } => {
                self.copying = Some(Copying {
                    of,
                    generation: self.screen.generation,
                    until: now + COPY_MS,
                    rows: None,
                    asked: false,
                });
            }
            TerminalsAct::OpenLink { link, .. } => match link.kind {
                TerminalLinkKind::Url => return Some(TerminalsNews::Link(link.target)),
                TerminalLinkKind::Path => {
                    let path = link.target;
                    return Some(TerminalsNews::OpenFile {
                        path,
                        line: link.line,
                    });
                }
            },
            TerminalsAct::KeepRunning { .. } => self.ending = false,
            TerminalsAct::TryAgain { .. } => self.failed = None,
            _ => {}
        }
        None
    }

    /// Something typed, or the pointer: to the shell now, held while the
    /// device is on its way, or dropped and said to be.
    fn input(&mut self, input: TerminalInput, now: Ms, cx: &mut Cx<'_>) {
        if self.gone || self.exited.is_some() {
            return;
        }
        let typed = typed(&input);
        self.started |= typed;
        if typed {
            // It is typed at the screen, and the reader goes there.
            self.reading = None;
        }
        let coming = self.terminal.is_none() || self.holding.is_some_and(|until| now < until);
        match &mut self.link {
            Link::Attached { stream, open: true } => {
                self.unsent &= !typed;
                cx.say(stream, says(Says::Input(input)));
            }
            _ if self.failed.is_some() => {}
            _ if coming => self.queue.push(input),
            _ => self.unsent |= typed,
        }
    }

    /// Asks for the history rows of `first..first + count` not held, unless
    /// asked for already.
    fn fetch(&mut self, first: u64, count: u64, cx: &mut Cx<'_>) -> bool {
        let missing = self.screen.missing(first, count);
        let Link::Attached { stream, open: true } = &mut self.link else {
            return !missing.is_empty();
        };
        let generation = self.screen.generation;
        let pages: BTreeSet<u64> = missing.iter().map(|row| row / PAGE * PAGE).collect();
        for page in pages {
            if self.fetching.contains(&(generation, page)) {
                continue;
            }
            self.fetching.push((generation, page));
            let fetch = TerminalFetchRows {
                generation,
                first: page,
                count: PAGE as u32,
            };
            cx.say(stream, says(Says::Fetch(fetch)));
        }
        !missing.is_empty()
    }
}

impl View {
    /// Hears its device, and opens, makes or lets go of its connection as
    /// it is on screen or not. Answers whether the view goes: its shell
    /// ended after it started, or it is out of sight and the device's list
    /// no longer has the shell.
    fn settle(
        &mut self,
        chat: &ChatId,
        shown: bool,
        listed: Option<&FollowTerminalsResponse>,
        cx: &mut Cx<'_>,
    ) -> bool {
        let now = cx.now;
        if let Some(folder) = folder_of(cx, chat) {
            self.folder = Some(folder);
        }
        if shown && !self.shown {
            // The person asked for it: the screen it was left with shows
            // at once, and what they type is held for a moment.
            self.holding = Some(now + LOST_MS);
            self.lost = false;
            self.unsent = false;
            self.again = false;
        }
        self.shown = shown;
        if let (Some(list), Some(terminal)) = (listed, &self.terminal) {
            let there = list
                .terminals
                .iter()
                .any(|summary| super::terminal_id_text(&summary.id) == *terminal);
            // One on screen keeps its last screen, marked ended: something
            // vanishing unexplained is worse.
            if self.listed && !there && !shown {
                return true;
            }
            self.listed |= there;
        }
        match &mut self.link {
            Link::Making(making) => {
                if let Some(made) = making.landed(chat, cx) {
                    self.link = Link::Idle;
                    match made {
                        Ok(made) => {
                            if let Some(terminal) = made.terminal {
                                self.terminal = Some(super::terminal_id_text(&terminal.id));
                                self.holding = Some(now + LOST_MS);
                            }
                        }
                        // Nothing typed under a failure reaches another
                        // shell.
                        Err(why) => {
                            self.failed = Some(problem(&why));
                            self.queue.clear();
                        }
                    }
                }
            }
            Link::Attached { .. } => self.hear(cx),
            Link::Waiting { at } => match now >= *at {
                true => self.link = Link::Idle,
                false => cx.wake(*at),
            },
            Link::Idle => {}
        }
        if !shown {
            // Out of sight it holds neither the size nor word of a command
            // that finished, and nothing is ended.
            if matches!(self.link, Link::Attached { .. } | Link::Waiting { .. }) {
                self.link = Link::Idle;
            }
            self.queue.clear();
            self.holding = None;
        } else if matches!(self.link, Link::Idle)
            && self.failed.is_none()
            && !self.gone
            && self.exited.is_none()
            && let Some(size) = self.size
            && let Some(folder) = self.folder.clone()
        {
            self.link = match &self.terminal {
                None => {
                    let make = CreateTerminalRequest {
                        folder,
                        size: Some(size),
                        agent_id: Some(chat.agent.agent.clone()),
                    };
                    Link::Making(Patient::start(chat, make, cx))
                }
                Some(terminal) => {
                    let open = TerminalOpen {
                        folder,
                        terminal_id: super::terminal_id_bytes(terminal),
                        size: Some(size),
                        appearance: appearance(self.dark) as i32,
                        again: self.again,
                        agent_id: Some(chat.agent.agent.clone()),
                        ..TerminalOpen::default()
                    };
                    let stream = cx
                        .host(&chat.profile, &chat.agent.host)
                        .converse(says(Says::Open(open)));
                    Link::Attached {
                        stream,
                        open: false,
                    }
                }
            };
        }
        // A shell being made holds what is typed until it is there.
        if let Some(until) = self.holding
            && self.terminal.is_some()
        {
            if now < until {
                cx.wake(until);
            } else {
                self.holding = None;
                self.lost = true;
                self.unsent |= self.queue.iter().any(typed);
                self.queue.clear();
            }
        }
        self.copy(cx);
        if let Some((first, count)) = self.reading {
            self.fetch(first, count, cx);
        }
        self.exited.is_some() && self.started
    }

    /// What the device said on the view's connection.
    fn hear(&mut self, cx: &mut Cx<'_>) {
        let View {
            link,
            screen,
            queue,
            holding,
            lost,
            started,
            exited,
            gone: ended_there,
            outputs,
            fetching,
            wait,
            again,
            ..
        } = self;
        let Link::Attached { stream, open } = link else {
            return;
        };
        let mut framed = None;
        while let Some(said) = cx.next_of(stream) {
            match said.of {
                Some(Said::Frame(frame)) => {
                    framed = Some(frame.number);
                    screen.apply(frame);
                    *started |= at_work(&screen.summary);
                    *lost = false;
                    *wait = FIRST_WAIT_MS;
                    if !*open {
                        *open = true;
                        *holding = None;
                        for input in queue.drain(..) {
                            cx.say(stream, says(Says::Input(input)));
                        }
                    }
                }
                Some(Said::Rows(rows)) => {
                    let page = rows.rows.first().map(|row| row.y / PAGE * PAGE);
                    fetching.retain(|(at, asked)| *at == rows.generation && Some(*asked) != page);
                    screen.apply_rows(rows);
                }
                Some(Said::Output(output)) => outputs.push(output),
                Some(Said::Exited(exit)) => *exited = Some(exit.exit_code),
                None => {}
            }
        }
        // The device sends the next frame only once this one is taken, so
        // a slow app is sent fewer rather than falling behind.
        if let Some(number) = framed
            && exited.is_none()
        {
            cx.say(stream, says(Says::Ack(number)));
        }
        let Some(ended) = cx.ended_of(stream) else {
            return;
        };
        if *open || holding.is_none() {
            *lost = true;
        }
        fetching.clear();
        *link = match ended {
            _ if exited.is_some() => Link::Idle,
            Some(why) if gone(&why) => {
                *ended_there = true;
                Link::Idle
            }
            // A device asleep or away answers nothing, and is tried again
            // however long that takes.
            _ => {
                *again = true;
                let at = cx.now + (*wait).max(FIRST_WAIT_MS);
                *wait = (*wait * 2).clamp(FIRST_WAIT_MS, LONGEST_WAIT_MS);
                cx.wake(at);
                Link::Waiting { at }
            }
        };
    }

    /// Takes a copy on as far as the rows it needs allow.
    fn copy(&mut self, cx: &mut Cx<'_>) {
        let Some(mut copying) = self.copying.take() else {
            return;
        };
        if cx.now >= copying.until || copying.generation != self.screen.generation {
            self.copy_failed = Some(TerminalProblem::Unreadable);
            return;
        }
        if copying.rows.is_none() {
            match &copying.of {
                TerminalCopyOf::Selection { selection } => {
                    copying.rows = Some(ordered(selection.start, selection.end));
                }
                TerminalCopyOf::Output { row } => {
                    let row = *row;
                    if let Some(at) = self.outputs.iter().position(|output| output.row == row) {
                        let Some(rows) = self.outputs.swap_remove(at).rows else {
                            cx.effect(Effect::Copy(String::new()));
                            return;
                        };
                        let first = TerminalPoint {
                            row: rows.first,
                            column: 0,
                        };
                        let last = TerminalPoint {
                            row: rows.last,
                            column: u32::MAX,
                        };
                        copying.rows = Some((first, last));
                    } else if !copying.asked
                        && let Link::Attached { stream, open: true } = &mut self.link
                    {
                        cx.say(stream, says(Says::Output(row)));
                        copying.asked = true;
                    }
                }
            }
        }
        if let Some((start, end)) = copying.rows
            && !self.fetch(start.row, end.row - start.row + 1, cx)
        {
            cx.effect(Effect::Copy(self.screen.text(start, end)));
            return;
        }
        cx.wake(copying.until);
        self.copying = Some(copying);
    }
}

fn ordered(a: TerminalPoint, b: TerminalPoint) -> (TerminalPoint, TerminalPoint) {
    if (a.row, a.column) <= (b.row, b.column) {
        (a, b)
    } else {
        (b, a)
    }
}

/// The view an act is for.
fn view_of(act: &TerminalsAct) -> Option<u64> {
    use TerminalsAct as A;
    match act {
        A::Sized { view, .. }
        | A::Appearance { view, .. }
        | A::Key { view, .. }
        | A::RowKey { view, .. }
        | A::Control { view, .. }
        | A::Paste { view, .. }
        | A::PasteAnyway { view }
        | A::KeepPaste { view }
        | A::Tap { view, .. }
        | A::Hold { view, .. }
        | A::Wheel { view, .. }
        | A::Focus { view, .. }
        | A::Raise { view }
        | A::Read { view, .. }
        | A::Copy { view, .. }
        | A::Send { view, .. }
        | A::OpenLink { view, .. }
        | A::End { view }
        | A::EndAnyway { view }
        | A::KeepRunning { view }
        | A::AskName { view }
        | A::Rename { view, .. }
        | A::TryAgain { view }
        | A::Close { view } => Some(*view),
        A::Open | A::New | A::Show { .. } | A::Name(_) | A::KeepName | A::Dismiss => None,
    }
}

/// The shell "Terminal" opens: the one used last that has not ended.
fn used_last(list: &FollowTerminalsResponse) -> Option<String> {
    list.terminals
        .iter()
        .filter(|summary| summary.state != Running::Exited as i32)
        .max_by_key(|summary| summary.used_at_ms)
        .map(|summary| super::terminal_id_text(&summary.id))
}

fn says(of: Says) -> AttachTerminalRequest {
    AttachTerminalRequest { of: Some(of) }
}

fn paste(text: String) -> TerminalInput {
    TerminalInput {
        of: Some(terminal_input::Of::Paste(text)),
    }
}

/// Whether `input` is something the person typed or pasted, rather than the
/// pointer or the view's focus.
fn typed(input: &TerminalInput) -> bool {
    !matches!(
        input.of,
        None | Some(terminal_input::Of::Mouse(_) | terminal_input::Of::Focus(_))
    )
}

fn appearance(dark: bool) -> TerminalAppearance {
    if dark {
        TerminalAppearance::Dark
    } else {
        TerminalAppearance::Light
    }
}

/// Whether the shell has shown a prompt or run a command.
fn at_work(summary: &TerminalSummary) -> bool {
    summary.state == Running::Prompt as i32 || !summary.command.is_empty()
}

/// The device answered, and said no in a way trying again will not mend.
/// A device out of reach may be back, whatever it was called.
fn gone(why: &Failure) -> bool {
    matches!(why, Failure::Refused(error) if matches!(
        error.code(),
        ErrorCode::NotFound
            | ErrorCode::PermissionDenied
            | ErrorCode::Unimplemented
            | ErrorCode::InvalidArgument
            | ErrorCode::FailedPrecondition
    ))
}

pub(super) fn problem(why: &Failure) -> TerminalProblem {
    match why {
        Failure::NotSent(NotSent::Unreachable) => TerminalProblem::Unreachable,
        why if why.unknown_there() => TerminalProblem::NotOffered,
        Failure::Refused(error) if error.code() == ErrorCode::NotFound => TerminalProblem::Ended,
        why => TerminalProblem::Said(why.to_string()),
    }
}

/// Whether the device has said it runs terminals for the agent.
pub(super) fn offered(chat: &ChatId, told: &Told) -> bool {
    told.terminals(chat).newest().is_some()
}
