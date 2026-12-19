//! The shells of the devices' workspaces: amux's own terminal, as its
//! process runs it, over a shell that says and does what a test has it.

use std::collections::{BTreeMap, VecDeque};
use std::task::Poll;

use app_core::kit::{Ms, Request, Response};
use futures_util::TryFutureExt as _;
use futures_util::stream::poll_fn as stream_of;
use node::Caller;
use node::handle::Host as _;
use node::terminals::{self, Asked};
use terminal_core::{ConnId, In, Now, Out, TerminalCore, Timing};
use ui_state::AgentKey;
use wire::{
    AttachTerminalRequest, AttachTerminalResponse, CaptureTerminalResponse, CloseTerminalResponse,
    CreateTerminalRequest, CreateTerminalResponse, EndTerminalResponse, FollowTerminalsResponse,
    RenameTerminalResponse, TerminalClosed, TerminalControlAnswer, TerminalControlRequest,
    TerminalOpen, TerminalSize, TerminalSpec, TerminalState, TerminalSummary,
    attach_terminal_request, terminal_control_event, terminal_control_request,
};

use crate::carry::{Answering, Written};
use crate::here::Here;
use crate::inside::Inside;
use crate::machine::person;
use crate::{Machine, Place};

/// What a shell with amux's integration writes at its prompt.
const PROMPT: &str = "\x1b]133;A\x07$ \x1b]133;B\x07";
/// How long a rename waits for the terminal to say its new name, as the node
/// waits.
const RENAME_PATIENCE_MS: Ms = 2_000;

/// Every device's shells, the ones that ended among them.
#[derive(Default)]
pub(crate) struct Shells {
    all: Vec<Running>,
    /// Why each device starts no more shells.
    failing: BTreeMap<usize, String>,
    /// The devices whose shells say nothing as they start.
    silent: Vec<usize>,
}

/// One terminal: its core, and what the core's driver would hold.
struct Running {
    at: usize,
    id: Vec<u8>,
    root: String,
    core: TerminalCore,
    /// How many connections it has had.
    connections: u64,
    daemon: ConnId,
    /// What it last told the daemon of itself.
    summary: TerminalSummary,
    answer: Option<TerminalControlAnswer>,
    views: BTreeMap<ConnId, View>,
    typed: Vec<u8>,
    /// Whether a command has the terminal rather than the shell.
    busy: bool,
    over: bool,
}

struct View {
    device: String,
    said: VecDeque<AttachTerminalResponse>,
    open: bool,
}

impl Running {
    fn step(&mut self, now: Ms, input: In) {
        self.does(now, input);
        self.due(now);
    }

    /// Does what has waited for `now`.
    fn due(&mut self, now: Ms) {
        while self.wakes_at().is_some_and(|at| at <= now) {
            self.does(now, In::Due);
        }
    }

    fn wakes_at(&self) -> Option<Ms> {
        let at = (!self.over).then(|| self.core.wake_at()).flatten();
        at.map(|at| at as Ms)
    }

    fn does(&mut self, now: Ms, input: In) {
        let now = now as u64;
        let now = Now {
            ms: now,
            unix_ms: now,
        };
        let mut inputs = VecDeque::from([input]);
        while let Some(input) = inputs.pop_front().filter(|_| !self.over) {
            let mut outs = Vec::new();
            self.core.step(now, input, &mut outs);
            for out in outs {
                match out {
                    Out::ToView(view, said) => self.view(view).said.push_back(said),
                    Out::ToDaemon(_, event) => match event.of {
                        Some(terminal_control_event::Of::Summary(summary)) => {
                            self.summary = summary;
                        }
                        Some(terminal_control_event::Of::Answer(answer)) => {
                            self.answer = Some(answer);
                        }
                        // The daemon's connection ends with the terminal.
                        Some(terminal_control_event::Of::Exited(_)) | None => {}
                    },
                    Out::Close(connection) => {
                        if let Some(view) = self.views.get_mut(&connection) {
                            view.open = false;
                        }
                    }
                    Out::WritePty(bytes) => self.typed.extend(bytes),
                    Out::Resize { .. } => {}
                    Out::AskForeground => inputs.push_back(In::Foreground(Some(!self.busy))),
                    Out::HangUp | Out::Kill => {
                        inputs.extend([In::Exited(None), In::OutputEnded]);
                    }
                    Out::Ended(_) => self.over = true,
                }
            }
        }
    }

    fn view(&mut self, connection: ConnId) -> &mut View {
        let view = self.views.get_mut(&connection);
        view.expect("the terminal speaks to views it has")
    }

    fn connects(&mut self) -> ConnId {
        self.connections += 1;
        ConnId(self.connections)
    }

    /// A daemon finds it, and knows no more of it than that until it speaks.
    fn dialled(&mut self, now: Ms) {
        self.summary = TerminalSummary {
            id: self.id.clone(),
            ..TerminalSummary::default()
        };
        self.daemon = self.connects();
        self.step(now, In::DaemonOpened(self.daemon));
    }

    /// Asks it as its daemon does. The shell here answers whatever the
    /// terminal asks of it, so the answer is there at once.
    fn asked(&mut self, now: Ms, of: terminal_control_request::Of) -> TerminalControlAnswer {
        let request = TerminalControlRequest {
            id: 1,
            of: Some(of),
        };
        self.step(now, In::FromDaemon(self.daemon, request));
        let answer = self.answer.take();
        answer.expect("a terminal answers its daemon")
    }
}

impl Shells {
    /// The terminals of the workspace at `root` of one device, oldest first.
    fn of<'a>(&'a self, at: usize, root: &'a str) -> impl Iterator<Item = (usize, &'a Running)> {
        let mut all = self.all.iter().enumerate();
        std::iter::from_fn(move || {
            all.find(|(_, shell)| shell.at == at && shell.root == root && !shell.over)
        })
    }

    pub(crate) fn wakes_at(&self) -> Option<Ms> {
        self.all.iter().filter_map(Running::wakes_at).min()
    }

    pub(crate) fn due(&mut self, now: Ms) {
        for shell in &mut self.all {
            shell.due(now);
        }
    }

    /// The daemon of `at` starts: the shells there run on without it, and
    /// it dials each.
    pub(crate) fn dialled(&mut self, now: Ms, at: usize) {
        for shell in self.all.iter_mut().filter(|shell| shell.at == at) {
            shell.dialled(now);
        }
    }

    /// Ends what runs on `at`, in the workspace at `root` or in all of them,
    /// as that goes.
    pub(crate) fn end(&mut self, now: Ms, at: usize, root: Option<&str>) {
        let ends = |shell: &&mut Running| {
            shell.at == at && !shell.over && root.is_none_or(|root| shell.root == root)
        };
        for shell in self.all.iter_mut().filter(ends) {
            shell.asked(
                now,
                terminal_control_request::Of::End(wire::TerminalControlEnd {}),
            );
        }
    }
}

impl Inside {
    /// Starts a shell in the workspace at `root`; which of all it is.
    fn start_shell(
        &mut self,
        at: usize,
        root: &str,
        size: Option<TerminalSize>,
    ) -> Result<usize, String> {
        if let Some(why) = self.terminals.failing.get(&at) {
            return Err(why.clone());
        }
        let now = self.now();
        let id = self.rng.bytes::<16>().to_vec();
        let spec = TerminalSpec {
            root: root.to_owned(),
            shell: "/bin/zsh".to_owned(),
            size,
            scrollback_lines: 0,
            id: id.clone(),
        };
        let began = Now {
            ms: now as u64,
            unix_ms: now as u64,
        };
        let core = TerminalCore::new(began, id.clone(), spec, Timing::default());
        let mut shell = Running {
            at,
            id,
            root: root.to_owned(),
            core: core.expect("a terminal is made"),
            connections: 0,
            daemon: ConnId(0),
            summary: TerminalSummary::default(),
            answer: None,
            views: BTreeMap::new(),
            typed: Vec::new(),
            busy: false,
            over: false,
        };
        // A shell that has not shown its prompt is still starting: it is
        // not waiting for a command.
        match self.terminals.silent.contains(&at) {
            true => shell.busy = true,
            false => shell.step(now, In::Bytes(PROMPT.into())),
        }
        shell.dialled(now);
        self.terminals.all.push(shell);
        Ok(self.terminals.all.len() - 1)
    }
}

// --- the calls ----------------------------------------------------------------

/// Which of the world's terminals a call names.
fn named(here: &Here, asked: &Asked, id: &[u8]) -> Result<usize, wire::Error> {
    let found = here.look(|inside| {
        let mut of = inside.terminals.of(here.at, &asked.root);
        of.find(|(_, shell)| shell.id == id).map(|(nth, _)| nth)
    });
    found.ok_or_else(terminals::not_there)
}

fn summary(here: &Here, nth: usize) -> TerminalSummary {
    here.look(|inside| inside.terminals.all[nth].summary.clone())
}

/// Asks a terminal as the daemon does.
fn control(here: &Here, nth: usize, of: terminal_control_request::Of) -> TerminalControlAnswer {
    here.act(|inside| {
        let now = inside.now();
        inside.terminals.all[nth].asked(now, of)
    })
}

/// Waits for the summary of a terminal to be as `is` has it, or for the
/// patience of whoever asked to run out; the summary then.
async fn says(here: &Here, nth: usize, is: impl Fn(&TerminalSummary) -> bool) -> TerminalSummary {
    let until = here.now_ms() + RENAME_PATIENCE_MS;
    here.waits(until, |inside| {
        is(&inside.terminals.all[nth].summary).then_some(())
    })
    .await;
    summary(here, nth)
}

async fn create(
    here: &Here,
    who: &Caller,
    request: CreateTerminalRequest,
) -> Result<CreateTerminalResponse, wire::Error> {
    let asked = terminals::asked(here, who, &request.folder, request.agent_id.as_deref()).await?;
    let made = here.act(|inside| inside.start_shell(here.at, &asked.root, request.size));
    let nth = made.map_err(|why| {
        let why = format!("starting a terminal: {why}");
        wire::Error::new(wire::ErrorCode::Unavailable, why)
    })?;
    let terminal = says(here, nth, |summary| {
        summary.state() != TerminalState::Unspecified
    })
    .await;
    Ok(CreateTerminalResponse {
        terminal: Some(terminal),
    })
}

async fn changed(here: &Here, who: &Caller, request: Request) -> Result<Response, wire::Error> {
    use terminal_control_request::Of;
    Ok(match request {
        Request::CreateTerminal(of) => {
            Response::CreateTerminal(Box::new(create(here, who, *of).await?))
        }
        Request::EndTerminal(of) => {
            let asked = terminals::asked(here, who, &of.folder, None).await?;
            let nth = named(here, &asked, &of.terminal_id)?;
            let ended = control(here, nth, Of::End(wire::TerminalControlEnd {})).ended;
            let ended = EndTerminalResponse { ended };
            Response::EndTerminal(Box::new(ended))
        }
        Request::CloseTerminal(of) => {
            let asked = terminals::asked(here, who, &of.folder, None).await?;
            let closed = match named(here, &asked, &of.terminal_id) {
                Ok(nth) => control(here, nth, Of::Close(wire::TerminalControlClose {})).closed(),
                Err(_) => TerminalClosed::Gone,
            };
            let closed = CloseTerminalResponse {
                closed: closed as i32,
            };
            Response::CloseTerminal(Box::new(closed))
        }
        Request::RenameTerminal(of) => {
            let asked = terminals::asked(here, who, &of.folder, None).await?;
            let nth = named(here, &asked, &of.terminal_id)?;
            control(here, nth, Of::Rename(of.name.clone()));
            let renamed = says(here, nth, |summary| terminals::renamed(summary, &of.name)).await;
            Response::RenameTerminal(Box::new(RenameTerminalResponse {
                terminal: Some(renamed),
            }))
        }
        Request::CaptureTerminal(of) => {
            let asked = terminals::asked(here, who, &of.folder, Some(&of.agent_id)).await?;
            let nth = named(here, &asked, &of.terminal_id)?;
            let answer = control(here, nth, Of::Capture(*of));
            let attachment = Some(terminals::captured(here, &asked, answer).await?);
            let captured = CaptureTerminalResponse { attachment };
            Response::CaptureTerminal(Box::new(captured))
        }
        other => unreachable!("{:?} is not about a terminal", other.kind()),
    })
}

/// Every terminal of `folder`, whenever one moves.
async fn follow(
    here: Here,
    who: Caller,
    folder: String,
) -> Result<impl futures_util::Stream<Item = Result<Response, wire::Error>>, wire::Error> {
    let asked = terminals::asked(&here, &who, &folder, None).await?;
    let mut last = None;
    Ok(stream_of(move |_| {
        let now = here.look(|inside| {
            let of = inside.terminals.of(here.at, &asked.root);
            FollowTerminalsResponse {
                terminals: of.map(|(_, shell)| shell.summary.clone()).collect(),
            }
        });
        if last.as_ref() == Some(&now) {
            return Poll::Pending;
        }
        last = Some(now.clone());
        Poll::Ready(Some(Ok(Response::Terminals(Box::new(now)))))
    }))
}

/// A view an app has of a terminal, which leaves as this goes.
struct Looking {
    place: Place,
    nth: usize,
    connection: ConnId,
}

impl Looking {
    fn step(&self, input: In) {
        self.place.if_there(|inside| {
            let now = inside.now();
            inside.terminals.all[self.nth].step(now, input);
            inside.asked += 1;
        });
    }

    /// What the terminal says next, or that it has no more to say.
    fn hears(&self) -> Poll<Option<AttachTerminalResponse>> {
        self.place.with(|inside| {
            let view = inside.terminals.all[self.nth].view(self.connection);
            match view.said.pop_front() {
                None if view.open => Poll::Pending,
                said => Poll::Ready(said),
            }
        })
    }
}

impl Drop for Looking {
    fn drop(&mut self) {
        self.step(In::ViewGone(self.connection));
    }
}

async fn attach(
    here: Here,
    who: Caller,
    first: AttachTerminalRequest,
    written: Written,
) -> Result<impl futures_util::Stream<Item = Result<Response, wire::Error>>, wire::Error> {
    let Some(attach_terminal_request::Of::Open(mut open)) = first.of else {
        unreachable!("an app opens a view with an open");
    };
    let asked = terminals::asked(&here, &who, &open.folder, open.agent_id.as_deref()).await?;
    let nth = named(&here, &asked, &open.terminal_id)?;
    if open.device.is_empty() {
        open.device = asked.device();
    }
    let connection = here.act(|inside| {
        let now = inside.now();
        inside.terminals.all[nth].looked_at(now, open)
    });
    let looking = Looking {
        place: here.place,
        nth,
        connection,
    };
    Ok(stream_of(move |_| {
        loop {
            let said = written.borrow_mut().pop_front();
            match said {
                Some(Request::AttachTerminal(said)) => {
                    looking.step(In::FromView(looking.connection, *said));
                }
                Some(other) => unreachable!("a view was told {:?}", other.kind()),
                None => break,
            }
        }
        let said = looking.hears();
        said.map(|said| said.map(|said| Ok(Response::AttachTerminal(Box::new(said)))))
    }))
}

impl Running {
    fn looked_at(&mut self, now: Ms, open: TerminalOpen) -> ConnId {
        let connection = self.connects();
        let view = View {
            device: open.device.clone(),
            said: VecDeque::new(),
            open: true,
        };
        self.views.insert(connection, view);
        self.step(now, In::ViewOpened(connection, open));
        connection
    }
}

/// Answers a call about terminals, where the device runs agents.
pub(crate) fn answer(
    here: Here,
    who: Caller,
    request: Request,
    written: Written,
) -> Option<Answering> {
    if !here.runs_agents() {
        return None;
    }
    Some(match request {
        Request::Terminals(of) => Box::pin(follow(here, who, of.folder).try_flatten_stream()),
        Request::AttachTerminal(first) => {
            Box::pin(attach(here, who, *first, written).try_flatten_stream())
        }
        request => crate::answer::one(async move { changed(&here, &who, request).await }),
    })
}

// --- for a test ---------------------------------------------------------------

/// A shell on a device: what a test has it say and do, and what reached it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terminal {
    place: Place,
    nth: usize,
}

impl Machine {
    /// The terminals that run on the device, oldest first.
    pub fn terminals(&self) -> Vec<Terminal> {
        self.place.with(|inside| {
            let all = inside.terminals.all.iter().enumerate();
            all.filter(|(_, shell)| shell.at == self.at && !shell.over)
                .map(|(nth, _)| Terminal {
                    place: self.place,
                    nth,
                })
                .collect()
        })
    }

    /// Somebody at this device starts a terminal where the agent works, with
    /// no app open.
    pub fn starts_terminal(&self, agent: &AgentKey) -> Terminal {
        let key = store::AgentKey {
            host: agent.host.clone(),
            agent: agent.agent.clone(),
        };
        let folder =
            self.store(|store| store.agent(&key).unwrap().expect("the agent exists").folder);
        let here = Here::new(self.place, self.at);
        let request = CreateTerminalRequest {
            folder,
            size: None,
            agent_id: Some(agent.agent.clone()),
        };
        let made = self.place.finish(create(&here, &person(), request));
        made.unwrap_or_else(|error| panic!("the terminal starts: {}", error.message));
        // Whoever follows the folder's terminals hears of the new one.
        self.place.work();
        let terminals = self.terminals();
        *terminals.last().expect("it runs")
    }

    /// Somebody at this device starts a standalone terminal in `folder`
    /// (empty for `$HOME`), with no agent.
    pub fn starts_terminal_in(&self, folder: &str) -> Terminal {
        let here = Here::new(self.place, self.at);
        let request = CreateTerminalRequest {
            folder: folder.to_owned(),
            size: None,
            agent_id: None,
        };
        let made = self.place.finish(create(&here, &person(), request));
        made.unwrap_or_else(|error| panic!("the terminal starts: {}", error.message));
        self.place.work();
        let terminals = self.terminals();
        *terminals.last().expect("it runs")
    }

    /// No shell starts on the device from now on, for this reason; or they
    /// do again.
    pub fn fails_to_start_terminals(&self, why: Option<&str>) {
        self.place.with(|inside| match why {
            Some(why) => drop(inside.terminals.failing.insert(self.at, why.to_owned())),
            None => drop(inside.terminals.failing.remove(&self.at)),
        });
    }

    /// The shells started on the device from now on show no prompt until a
    /// test has them.
    pub fn terminals_start_silent(&self) {
        self.place
            .with(|inside| inside.terminals.silent.push(self.at));
    }
}

impl Terminal {
    fn with<R>(&self, f: impl FnOnce(Ms, &mut Running) -> R) -> R {
        let done = self.place.with(|inside| {
            let now = inside.now();
            f(now, &mut inside.terminals.all[self.nth])
        });
        self.place.work();
        done
    }

    /// The host's name for it.
    pub fn id(&self) -> String {
        self.with(|_, shell| wire::format_uuid(&shell.id).unwrap_or_default())
    }

    /// Output: what the shell or what it runs prints.
    pub fn prints(&self, text: &str) {
        self.with(|now, shell| shell.step(now, In::Bytes(text.into())));
    }

    /// The shell shows its prompt, after whatever it last printed.
    pub fn prompt(&self) {
        self.with(|_, shell| shell.busy = false);
        self.prints(PROMPT);
    }

    /// The shell echoes a command and starts it.
    pub fn runs(&self, command: &str) {
        self.with(|_, shell| shell.busy = true);
        let line: String = command.bytes().map(|byte| format!("%{byte:02x}")).collect();
        self.prints(&format!("{command}\r\n\x1b]133;C;cmdline_url={line}\x07"));
    }

    /// The command it runs ends with this status, and the prompt is back.
    pub fn command_ends(&self, status: i32) {
        self.with(|_, shell| shell.busy = false);
        self.prints(&format!("\x1b]133;D;{status}\x07{PROMPT}"));
    }

    /// The shell exits by itself.
    pub fn exits(&self, status: i32) {
        self.with(|now, shell| {
            shell.step(now, In::Exited(Some(status)));
            shell.step(now, In::OutputEnded);
        });
    }

    /// Everything typed into it so far.
    pub fn typed(&self) -> String {
        self.with(|_, shell| String::from_utf8_lossy(&shell.typed).into_owned())
    }

    /// Its columns and rows.
    pub fn size(&self) -> (u16, u16) {
        self.with(|_, shell| shell.core.size())
    }

    /// The devices looking at it, in the order they came.
    pub fn viewers(&self) -> Vec<String> {
        self.with(|_, shell| {
            let open = shell.views.values().filter(|view| view.open);
            open.map(|view| view.device.clone()).collect()
        })
    }

    pub fn is_running(&self) -> bool {
        self.with(|_, shell| !shell.over)
    }
}
