//! Terminals on a chat, as an app draws them: the workspace's list, and
//! the one terminal open on the chat, its frames applied to a shared grid
//! model so every app only draws.
//!
//! A frame is acked when the app takes what moved, not when it arrives:
//! the host sends the next only then, so an app that draws slowly is sent
//! fewer frames rather than falling behind.

mod grid;
mod keys;
mod links;

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use client::terminals::AgentTerminals;
use client::{NotSent, RpcError};
use futures_util::StreamExt;
use grid::Screen;
use keys::KeyRow;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;
use wire::ErrorCode;
use wire::experimental::{
    TerminalAppearance, TerminalClientMessage, TerminalFetchRows, TerminalInput, TerminalList,
    TerminalMouse, TerminalMouseAction, TerminalMouseButton, TerminalOpen, TerminalOutputRows,
    TerminalRowRange, TerminalSize, TerminalState, TerminalSummary, terminal_capture_request,
    terminal_client_message, terminal_host_message, terminal_input,
};

use crate::coalesce::WakeFn;
use crate::values::{
    DraftAttachment, TerminalCaptureOf, TerminalControlKey, TerminalCopyOf, TerminalCursorRoom,
    TerminalDelta, TerminalHeader, TerminalHistoryLine, TerminalItem, TerminalKeyPress,
    TerminalLineAt, TerminalListView, TerminalOutcome, TerminalPoint, TerminalRowKey,
    TerminalRunState,
};

/// History is fetched in pages of this many rows.
const PAGE: u64 = 200;
/// The longest wait between tries to reach a terminal or its list again.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long what a person asked for waits on a host that is out of reach:
/// long enough for a phone back from another app to reconnect.
const RECONNECT: Duration = Duration::from_secs(10);
/// How long a terminal being opened has to answer before it is out of reach
/// and what was typed at it is dropped: as long as the apps show the screen
/// it was left with before they dim it.
const LOST: Duration = Duration::from_secs(1);
/// How long a copy waits for the history it needs: all a terminal keeps is
/// a few megabytes.
const COPY: Duration = Duration::from_secs(20);

/// One terminal open on a chat.
pub struct TerminalSession {
    terminals: AgentTerminals,
    id: String,
    state: Mutex<State>,
    wake: WakeFn,
    /// The host said something, for a copy waiting on its rows.
    heard: Notify,
    pump: Mutex<Option<JoinHandle<()>>>,
}

struct State {
    screen: Screen,
    keys: KeyRow,
    to_host: Option<mpsc::UnboundedSender<TerminalClientMessage>>,
    /// What was typed before the host first answered, which it then gets.
    /// None from then on, and once the terminal is [`LOST`]: keys typed at a
    /// dimmed screen are dropped, not run later out of sight.
    early: Option<Vec<TerminalInput>>,
    /// What was typed last was dropped.
    unsent: bool,
    /// A frame arrived on the current call.
    connected: bool,
    exited: Option<Option<i32>>,
    /// Its shell reached a prompt, ran a command or was typed at, so it
    /// started as it should.
    started: bool,
    /// The host no longer has the terminal, or will not show it.
    gone: bool,
    /// The frame applied and not yet taken by the app.
    unacked: Option<u64>,
    size: TerminalSize,
    dark: bool,
    /// The person closed the view.
    closing: bool,
    /// The header as handed over last.
    handed: Option<TerminalHeader>,
    /// History pages asked for and not yet answered, at the generation
    /// they were asked at.
    fetching: HashSet<(u64, u64)>,
    /// Where the output of commands asked about is, as the host answered.
    outputs: Vec<TerminalOutputRows>,
}

impl State {
    /// Asks for the history rows of `first..first + count` not held, and
    /// answers whether there are any.
    fn fetch_missing(&mut self, first: u64, count: u64) -> bool {
        let missing = self.screen.missing(first, count);
        if self.to_host.is_some() {
            let generation = self.screen.generation;
            let pages: BTreeSet<u64> = missing.iter().map(|row| row / PAGE * PAGE).collect();
            for page in pages {
                if self.fetching.insert((generation, page)) {
                    TerminalSession::send(
                        self,
                        terminal_client_message::Of::Fetch(TerminalFetchRows {
                            generation,
                            first: page,
                            count: PAGE as u32,
                        }),
                    );
                }
            }
        }
        !missing.is_empty()
    }
}

impl TerminalSession {
    /// Opens a view of terminal `id` at `size`, reconnecting whenever the
    /// call drops until the terminal exits or the view closes; `wake`
    /// tells the app something moved.
    pub(crate) fn open(
        terminals: AgentTerminals,
        id: String,
        size: TerminalSize,
        dark: bool,
        wake: WakeFn,
    ) -> Arc<TerminalSession> {
        let session = Arc::new(TerminalSession {
            terminals,
            id,
            state: Mutex::new(State {
                screen: Screen::default(),
                keys: KeyRow::default(),
                to_host: None,
                early: Some(Vec::new()),
                unsent: false,
                connected: false,
                exited: None,
                started: false,
                gone: false,
                unacked: None,
                size,
                dark,
                closing: false,
                handed: None,
                fetching: HashSet::new(),
                outputs: Vec::new(),
            }),
            wake,
            heard: Notify::new(),
            pump: Mutex::new(None),
        });
        let pump = tokio::spawn(pump(Arc::downgrade(&session)));
        *session.pump.lock().unwrap() = Some(pump);
        let opening = Arc::downgrade(&session);
        tokio::spawn(async move {
            tokio::time::sleep(LOST).await;
            if let Some(session) = opening.upgrade() {
                session.drop_early();
            }
        });
        session
    }

    /// Lets go of what was typed at a host that has still not answered.
    fn drop_early(&self) {
        {
            let mut state = self.state();
            let dropped = state.early.take().unwrap_or_default();
            if !dropped.iter().any(typed) {
                return;
            }
            state.unsent = true;
        }
        (self.wake)();
    }

    /// Whether what was typed last was dropped, the host being out of reach.
    pub(crate) fn unsent(&self) -> bool {
        self.state().unsent
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn send(state: &State, of: terminal_client_message::Of) {
        if let Some(to_host) = &state.to_host {
            let _ = to_host.send(TerminalClientMessage { of: Some(of) });
        }
    }

    fn input(state: &mut State, input: TerminalInput) {
        state.started = true;
        if let Some(early) = &mut state.early {
            early.push(input);
            return;
        }
        if typed(&input) {
            let over = state.exited.is_some() || state.gone;
            state.unsent = state.to_host.is_none() && !over;
        }
        Self::send(state, terminal_client_message::Of::Input(input));
    }

    /// What moved since the app last took it, everything with `whole`;
    /// None when nothing did. Taking it acks the frame it shows.
    pub fn hand_over(&self, whole: bool) -> Option<TerminalDelta> {
        let mut state = self.state();
        if !state.screen.framed && !state.gone && !whole {
            return None;
        }
        if let Some(number) = state.unacked.take() {
            Self::send(&state, terminal_client_message::Of::Ack(number));
        }
        let header = header(&state, &self.id);
        let moved = state.screen.take(whole);
        let header_moved = state.handed.as_ref() != Some(&header);
        if !whole && !moved.full && moved.lines.is_empty() && !moved.history && !header_moved {
            return None;
        }
        state.handed = Some(header.clone());
        Some(TerminalDelta {
            header,
            full: moved.full,
            lines: moved
                .lines
                .into_iter()
                .map(|(index, line)| TerminalLineAt { index, line })
                .collect(),
            history_moved: moved.history,
        })
    }

    /// History rows from `first`, `count` of them, as far as they are held;
    /// those that are not are asked for, and a delta says when they land.
    pub fn history(&self, first: u64, count: u64) -> Vec<TerminalHistoryLine> {
        let mut state = self.state();
        state.fetch_missing(first, count);
        state
            .screen
            .history_lines(first, count)
            .into_iter()
            .map(|(row, line)| TerminalHistoryLine { row, line })
            .collect()
    }

    /// A key typed on the app's keyboard, or text it typed.
    pub fn press(&self, press: TerminalKeyPress) {
        let mut state = self.state();
        for input in state.keys.press(press) {
            Self::input(&mut state, input);
        }
        (self.wake)();
    }

    /// A key on the phone's key row.
    pub fn row_key(&self, key: TerminalRowKey) {
        let mut state = self.state();
        if let Some(input) = state.keys.row_key(key) {
            Self::input(&mut state, input);
        }
        (self.wake)();
    }

    /// ⌃ on the key row tapped, or double-tapped.
    pub fn tap_control(&self, double: bool) {
        self.state().keys.tap_control(double);
        (self.wake)();
    }

    /// Text pasted: the program takes it whole when it asked to; the app
    /// asks the person first when it holds a line break and the header
    /// says the program would not.
    pub fn paste(&self, text: String) {
        Self::input(
            &mut self.state(),
            TerminalInput {
                of: Some(terminal_input::Of::Paste(text)),
            },
        );
        (self.wake)();
    }

    /// A tap at `line`, `column` of the screen: in the command being typed
    /// it moves the cursor there, and says so.
    pub fn tap(&self, line: u32, column: u32) -> bool {
        let mut state = self.state();
        let Some(arrows) = state.screen.arrows_to(line, column) else {
            return false;
        };
        let code = if arrows < 0 {
            wire::experimental::TerminalKeyCode::Left
        } else {
            wire::experimental::TerminalKeyCode::Right
        };
        for _ in 0..arrows.unsigned_abs() {
            Self::input(&mut state, keys::key_input(code, "", 0));
        }
        true
    }

    /// How far ← and → move the cursor in the command being typed, for a
    /// drag along it: past its end → would take a grey suggestion. None
    /// when the shell does not say it is taking a command.
    pub fn cursor_room(&self) -> Option<TerminalCursorRoom> {
        let (before, after) = self.state().screen.cursor_room()?;
        Some(TerminalCursorRoom { before, after })
    }

    /// The scroll wheel at `line`, `column`, sent to a program that takes
    /// the mouse; a view that holds no such program scrolls its history
    /// instead and sends nothing.
    pub fn wheel(&self, up: bool, line: u32, column: u32) {
        let mut state = self.state();
        if !state.screen.modes.mouse {
            return;
        }
        Self::input(
            &mut state,
            TerminalInput {
                of: Some(terminal_input::Of::Mouse(TerminalMouse {
                    action: TerminalMouseAction::Press as i32,
                    button: if up {
                        TerminalMouseButton::WheelUp
                    } else {
                        TerminalMouseButton::WheelDown
                    } as i32,
                    mods: 0,
                    col: column,
                    row: line,
                })),
            },
        );
    }

    /// The view gained or lost focus, for programs that ask.
    pub fn focus(&self, focused: bool) {
        Self::send(
            &self.state(),
            terminal_client_message::Of::Input(TerminalInput {
                of: Some(terminal_input::Of::Focus(focused)),
            }),
        );
    }

    /// The view's size changed.
    pub fn resize(&self, cols: u32, rows: u32) {
        let mut state = self.state();
        let size = TerminalSize { cols, rows };
        if state.size == size {
            return;
        }
        state.size = size;
        Self::send(&state, terminal_client_message::Of::Resize(size));
    }

    /// The view wants the terminal's size again: "Use this window", or the
    /// view focused.
    pub fn raise(&self) {
        Self::send(&self.state(), terminal_client_message::Of::Raise(true));
    }

    /// The app's appearance flipped.
    pub fn appearance(&self, dark: bool) {
        let mut state = self.state();
        if state.dark == dark {
            return;
        }
        state.dark = dark;
        Self::send(
            &state,
            terminal_client_message::Of::Appearance(appearance(dark) as i32),
        );
    }

    /// The text of a selection or of a command's output, for the clipboard.
    /// The history it covers is fetched first, so it is all there.
    pub async fn copy(&self, of: TerminalCopyOf) -> TerminalOutcome {
        match tokio::time::timeout(COPY, self.copied(of)).await {
            Ok(Some(text)) => TerminalOutcome::Copied { text },
            _ => TerminalOutcome::Failed {
                reason: "The text could not be read.".into(),
            },
        }
    }

    /// None when the history moved under the rows meanwhile: what they held
    /// is elsewhere, or gone.
    async fn copied(&self, of: TerminalCopyOf) -> Option<String> {
        let generation = self.state().screen.generation;
        let (start, end) = match of {
            TerminalCopyOf::Selection { selection } => {
                let (start, end) = (selection.start, selection.end);
                if (start.row, start.column) <= (end.row, end.column) {
                    (start, end)
                } else {
                    (end, start)
                }
            }
            TerminalCopyOf::Output { row } => match self.output(row, generation).await? {
                Some(rows) => (
                    TerminalPoint {
                        row: rows.first,
                        column: 0,
                    },
                    TerminalPoint {
                        row: rows.last,
                        column: u32::MAX,
                    },
                ),
                None => return Some(String::new()),
            },
        };
        self.heard(|state| {
            if state.screen.generation != generation {
                return Some(None);
            }
            let missing = state.fetch_missing(start.row, end.row - start.row + 1);
            (!missing).then(|| Some(state.screen.text(start, end)))
        })
        .await
    }

    /// The rows the command marked on `row` wrote, as the host answers; the
    /// inner None when it wrote nothing.
    async fn output(&self, row: u64, generation: u64) -> Option<Option<TerminalRowRange>> {
        {
            let mut state = self.state();
            state.outputs.retain(|output| output.row != row);
            Self::send(&state, terminal_client_message::Of::Output(row));
        }
        self.heard(|state| {
            if state.screen.generation != generation || state.to_host.is_none() {
                return Some(None);
            }
            let at = state.outputs.iter().position(|output| output.row == row)?;
            Some(Some(state.outputs.swap_remove(at).rows))
        })
        .await
    }

    /// Waits, looking again at each word from the host, until `look`
    /// answers.
    async fn heard<T>(&self, mut look: impl FnMut(&mut State) -> Option<T>) -> T {
        loop {
            let mut heard = std::pin::pin!(self.heard.notified());
            heard.as_mut().enable();
            if let Some(answer) = look(&mut self.state()) {
                return answer;
            }
            heard.await;
        }
    }

    /// The word at `point`, which a long press selects.
    pub fn word_at(&self, point: TerminalPoint) -> Option<(TerminalPoint, TerminalPoint)> {
        self.state().screen.word_at(point)
    }

    /// Captures a command, rows or the screen as an attachment for the
    /// agent, made on its host.
    pub async fn capture(&self, of: TerminalCaptureOf) -> TerminalOutcome {
        let what = match of {
            TerminalCaptureOf::Command { row } => terminal_capture_request::What::CommandRow(row),
            TerminalCaptureOf::Rows { first, last } => {
                terminal_capture_request::What::Rows(TerminalRowRange { first, last })
            }
            TerminalCaptureOf::Screen => terminal_capture_request::What::Screen(true),
        };
        let captured = reaching(|| {
            let (terminals, id, what) = (self.terminals.clone(), self.id.clone(), what);
            async move { terminals.capture(&id, what).await }
        });
        match captured.await {
            Ok(attachment) => match DraftAttachment::from_wire(&attachment) {
                Some(attachment) => TerminalOutcome::Captured { attachment },
                None => TerminalOutcome::Failed {
                    reason: "the capture came back empty".into(),
                },
            },
            Err(error) => failed(&error),
        }
    }

    /// The person closed the view on purpose: the terminal ends if it waits
    /// at its prompt and no other view holds it. Answers false with no call
    /// open to say so on, unless its shell exited.
    pub fn close(&self) -> bool {
        let mut state = self.state();
        state.closing = true;
        Self::send(&state, terminal_client_message::Of::Close(true));
        state.to_host.take().is_some() || state.exited.is_some()
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        if let Some(pump) = self.pump.lock().unwrap().take() {
            pump.abort();
        }
    }
}

/// Holds the view open: attaches, applies what the host sends, and
/// attaches again when the call drops, until the terminal exits, the view
/// closes or the terminal turns out to be gone.
async fn pump(session: Weak<TerminalSession>) {
    let mut wait = Duration::from_millis(100);
    loop {
        let Some((terminals, open, asked_dark, wake)) = session.upgrade().map(|session| {
            let state = session.state();
            let open = TerminalOpen {
                agent_id: Vec::new(),
                terminal_id: session.id.clone(),
                size: Some(state.size),
                appearance: appearance(state.dark) as i32,
                device: String::new(),
                again: false,
            };
            (
                session.terminals.clone(),
                open,
                state.dark,
                session.wake.clone(),
            )
        }) else {
            return;
        };
        let asked_size = open.size;
        match terminals.attach(open).await {
            Ok(attached) => {
                let mut from_host = attached.from_host;
                if let Some(session) = session.upgrade() {
                    let mut state = session.state();
                    if state.closing {
                        return;
                    }
                    state.to_host = Some(attached.to_host);
                    // What moved or was asked for while the call was on its
                    // way.
                    state.fetching.clear();
                    if Some(state.size) != asked_size {
                        let size = state.size;
                        TerminalSession::send(&state, terminal_client_message::Of::Resize(size));
                    }
                    if state.dark != asked_dark {
                        let shown = appearance(state.dark) as i32;
                        TerminalSession::send(
                            &state,
                            terminal_client_message::Of::Appearance(shown),
                        );
                    }
                    for input in state.early.take().unwrap_or_default() {
                        TerminalSession::send(&state, terminal_client_message::Of::Input(input));
                    }
                }
                while let Some(message) = from_host.next().await {
                    let Ok(message) = message else { break };
                    let Some(session) = session.upgrade() else {
                        return;
                    };
                    let mut state = session.state();
                    match message.of {
                        Some(terminal_host_message::Of::Frame(frame)) => {
                            state.unacked = Some(frame.number);
                            state.screen.apply(frame);
                            state.started |= at_work(&state.screen.summary);
                            state.connected = true;
                            wait = Duration::from_millis(100);
                        }
                        Some(terminal_host_message::Of::Rows(rows)) => {
                            let generation = rows.generation;
                            state.fetching.retain(|(at, page)| {
                                *at == generation
                                    && !rows
                                        .rows
                                        .first()
                                        .is_some_and(|row| row.y / PAGE * PAGE == *page)
                            });
                            state.screen.apply_rows(rows);
                        }
                        Some(terminal_host_message::Of::Output(output)) => {
                            state.outputs.push(output);
                        }
                        Some(terminal_host_message::Of::Exited(exited)) => {
                            state.exited = Some(exited.exit_code);
                            state.connected = false;
                            state.to_host = None;
                            drop(state);
                            session.heard.notify_waiters();
                            wake();
                            return;
                        }
                        None => {}
                    }
                    drop(state);
                    session.heard.notify_waiters();
                    wake();
                }
            }
            Err(error) if gone(&error) => {
                if let Some(session) = session.upgrade() {
                    session.state().gone = true;
                }
                wake();
                return;
            }
            Err(_) => {}
        }
        let Some(session) = session.upgrade() else {
            return;
        };
        {
            let mut state = session.state();
            state.to_host = None;
            state.connected = false;
            state.unacked = None;
            if state.closing {
                return;
            }
        }
        session.heard.notify_waiters();
        drop(session);
        wake();
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(PATIENCE);
    }
}

/// Ends terminal `id` if it waits at its prompt with no view, as closing a
/// view of it on purpose would: for a tab closed while another showed, when
/// its view had already left.
pub(crate) async fn close_left(
    terminals: AgentTerminals,
    id: String,
    size: TerminalSize,
    dark: bool,
) {
    let open = TerminalOpen {
        agent_id: Vec::new(),
        terminal_id: id,
        size: Some(size),
        appearance: appearance(dark) as i32,
        device: String::new(),
        again: false,
    };
    let Ok(attached) = reaching(|| terminals.attach(open.clone())).await else {
        return;
    };
    let _ = attached.to_host.send(TerminalClientMessage {
        of: Some(terminal_client_message::Of::Close(true)),
    });
    // The host ends the call once it has read that.
    let mut from_host = attached.from_host;
    while let Some(Ok(_)) = from_host.next().await {}
}

/// Makes `call` again while it cannot reach its host, for as long as
/// [`RECONNECT`]. A call that never left its device did nothing, so making
/// it again does it once.
pub(crate) async fn reaching<T, F>(call: impl Fn() -> F) -> Result<T, RpcError>
where
    F: Future<Output = Result<T, RpcError>>,
{
    let until = tokio::time::Instant::now() + RECONNECT;
    loop {
        let answer = call().await;
        let away = matches!(&answer, Err(error) if error.not_sent() == Some(NotSent::Unreachable));
        if !away || tokio::time::Instant::now() >= until {
            return answer;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The call failed in a way trying again will not mend: the host answered,
/// and said no. A host out of reach may be back, whatever code says so.
fn gone(error: &RpcError) -> bool {
    error.not_sent().is_none()
        && matches!(
            error.code(),
            Some(
                ErrorCode::NotFound
                    | ErrorCode::PermissionDenied
                    | ErrorCode::Unimplemented
                    | ErrorCode::InvalidArgument
                    | ErrorCode::FailedPrecondition
            )
        )
}

fn reason(error: &RpcError) -> String {
    match error.code() {
        Some(ErrorCode::NotFound) => "This terminal has ended.".into(),
        Some(ErrorCode::Unimplemented) => "This device does not run terminals.".into(),
        _ => error.to_string(),
    }
}

fn failed(error: &RpcError) -> TerminalOutcome {
    TerminalOutcome::Failed {
        reason: reason(error),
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
    summary.state == TerminalState::Prompt as i32 || !summary.command.is_empty()
}

fn header(state: &State, id: &str) -> TerminalHeader {
    let screen = &state.screen;
    let over = state.exited.is_some() || state.gone;
    let mut item = item(&screen.summary);
    item.id = id.to_owned();
    if over {
        item.state = TerminalRunState::Exited;
    }
    TerminalHeader {
        id: id.to_owned(),
        item,
        cols: screen.cols,
        rows: screen.rows,
        cursor: screen.cursor_view(),
        title: screen.title.clone(),
        alt_screen: screen.modes.alt_screen,
        mouse: screen.modes.mouse,
        password: screen.modes.password,
        bracketed_paste: screen.modes.bracketed_paste,
        sized_here: screen.view.sized_here,
        sized_for: screen.view.sized_for.clone(),
        views: screen.view.views,
        scrollback: screen.scrollback,
        connected: state.connected,
        exited: over,
        exit_code: state.exited.flatten(),
        finished: state.exited.is_some() && state.started,
        keys: KeyRow::keys(screen.modes.alt_screen),
        control: if over {
            TerminalControlKey::Off
        } else {
            state.keys.control
        },
    }
}

/// A terminal as a list shows it.
pub(crate) fn item(summary: &TerminalSummary) -> TerminalItem {
    TerminalItem {
        id: summary.id.clone(),
        name: summary.name.clone(),
        state: match TerminalState::try_from(summary.state).unwrap_or(TerminalState::Prompt) {
            TerminalState::Running => TerminalRunState::Running,
            TerminalState::Exited => TerminalRunState::Exited,
            _ => TerminalRunState::Prompt,
        },
        command: summary.command.clone(),
        exit_code: summary.exit_code,
        last_line: summary.last_line.clone(),
        cwd: summary.cwd.clone(),
        views: summary.views,
        running_since_ms: summary.running_since_ms,
        used_at_ms: summary.used_at_ms,
    }
}

/// The workspace's terminals, followed while a list shows them.
pub struct TerminalsFollow {
    state: Mutex<ListState>,
    task: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Default)]
struct ListState {
    list: Option<TerminalListView>,
    moved: bool,
}

impl TerminalsFollow {
    pub(crate) fn start(terminals: AgentTerminals, wake: WakeFn) -> Arc<TerminalsFollow> {
        let follow = Arc::new(TerminalsFollow {
            state: Mutex::new(ListState::default()),
            task: Mutex::new(None),
        });
        let task = tokio::spawn(follow_list(Arc::downgrade(&follow), terminals, wake));
        *follow.task.lock().unwrap() = Some(task);
        follow
    }

    /// The list, when it moved since last handed over or with `whole`.
    pub fn hand_over(&self, whole: bool) -> Option<TerminalListView> {
        let mut state = self.state.lock().unwrap();
        let moved = std::mem::take(&mut state.moved);
        if whole || moved {
            state.list.clone()
        } else {
            None
        }
    }

    /// The list as last heard, once heard.
    pub fn list(&self) -> Option<TerminalListView> {
        self.state.lock().unwrap().list.clone()
    }
}

impl Drop for TerminalsFollow {
    fn drop(&mut self) {
        if let Some(task) = self.task.lock().unwrap().take() {
            task.abort();
        }
    }
}

async fn follow_list(follow: Weak<TerminalsFollow>, terminals: AgentTerminals, wake: WakeFn) {
    let mut wait = Duration::from_millis(100);
    loop {
        match terminals.follow().await {
            Ok(mut lists) => {
                while let Some(Ok(list)) = lists.next().await {
                    let Some(follow) = follow.upgrade() else {
                        return;
                    };
                    let mut state = follow.state.lock().unwrap();
                    state.list = Some(list_view(&list));
                    state.moved = true;
                    drop(state);
                    wake();
                    wait = Duration::from_millis(100);
                }
            }
            Err(error) if error.code() == Some(ErrorCode::Unimplemented) => {
                let Some(follow) = follow.upgrade() else {
                    return;
                };
                let mut state = follow.state.lock().unwrap();
                state.list = Some(TerminalListView {
                    offered: false,
                    terminals: Vec::new(),
                });
                state.moved = true;
                drop(state);
                wake();
                return;
            }
            Err(_) => {}
        }
        if follow.upgrade().is_none() {
            return;
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(PATIENCE);
    }
}

pub(crate) fn list_view(list: &TerminalList) -> TerminalListView {
    TerminalListView {
        offered: true,
        terminals: list.terminals.iter().map(item).collect(),
    }
}

/// The terminal "Terminal" opens: the one used last that has not exited,
/// or none, when a new one is made.
pub(crate) fn used_last(list: &TerminalList) -> Option<String> {
    list.terminals
        .iter()
        .filter(|summary| summary.state != TerminalState::Exited as i32)
        .max_by_key(|summary| summary.used_at_ms)
        .map(|summary| summary.id.clone())
}

/// The workspace's terminals, read once.
pub(crate) async fn read_list(terminals: AgentTerminals) -> Result<TerminalList, RpcError> {
    let mut lists = terminals.follow().await?;
    match lists.next().await {
        Some(list) => list,
        None => Ok(TerminalList::default()),
    }
}

pub(crate) fn failure(error: &RpcError) -> TerminalOutcome {
    failed(error)
}

#[cfg(test)]
mod tests;
