//! A terminal run in the test's process, and clients that talk to it over
//! its socket as the daemon and the apps do.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use agent_dir::local_socket::{self, LocalStream};
use agent_dir::{read_message, write_message};
use tempfile::TempDir;
use terminal::{Options, Timing};
use tokio::io::{ReadHalf, WriteHalf};
use tokio::task::JoinHandle;
use wire::{
    AttachTerminalRequest, AttachTerminalResponse, TerminalAppearance, TerminalCommandMark,
    TerminalConnect, TerminalControlAnswer, TerminalControlEvent, TerminalControlHello,
    TerminalControlRequest, TerminalFetchRows, TerminalFrame, TerminalInput, TerminalOpen,
    TerminalRow, TerminalSize, TerminalSpec, TerminalSummary, attach_terminal_request,
    attach_terminal_response, terminal_connect, terminal_control_event, terminal_control_request,
    terminal_input,
};

/// How long a test waits for what it expects before failing.
const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Zsh,
    Bash,
    Fish,
    /// PowerShell 7 or Windows PowerShell; tested on Windows, whose shell
    /// it is.
    Pwsh,
    /// The PowerShell that comes with Windows, told to run no scripts, as it
    /// is until somebody allows them.
    NoScripts,
    /// A POSIX shell amux has no integration for.
    Plain,
}

/// What the tests type, said in one shell's language.
pub struct Says {
    /// A job that says "started", then waits.
    pub job: &'static str,
    /// Goes to [`Says::folder`], then fails with 1.
    pub fail_elsewhere: &'static str,
    pub go: &'static str,
    /// How the folder it goes to ends.
    pub folder: &'static str,
    /// Prints the terminal's width, and its rows and columns.
    pub columns: &'static str,
    pub size: &'static str,
    /// Prints "alpha", then "beta" in red, then fails with 1; the colour it
    /// is red in.
    pub colours: &'static str,
    pub red: u32,
    /// Prints lines of "y", as many bytes as a flood has, then "done".
    pub flood: &'static str,
}

const POSIX: Says = Says {
    job: "sh -c 'echo started; exec sleep 100'",
    fail_elsewhere: "cd /tmp && false",
    go: "cd /tmp",
    folder: "/tmp",
    columns: "echo $COLUMNS",
    size: "stty size",
    colours: "printf 'alpha\\n\\033[31mbeta\\033[0m\\n'; false",
    red: 1,
    flood: "yes | head -c 3000000; echo done",
};

const POWERSHELL: Says = Says {
    job: "& { 'started'; Start-Sleep 100 }",
    fail_elsewhere: "cd C:\\Windows; cmd /c exit 1",
    go: "cd C:\\Windows",
    folder: "/Windows",
    columns: "[Console]::WindowWidth",
    size: "'{0} {1}' -f [Console]::WindowHeight, [Console]::WindowWidth",
    colours: "Write-Host alpha; Write-Host beta -ForegroundColor DarkRed; cmd /c exit 1",
    red: 1,
    flood: "[Console]::Write(\"y`r`n\" * 300000); echo done",
};

impl Shell {
    /// The shells with integration this machine has.
    pub fn integrated() -> Vec<Shell> {
        [Shell::Zsh, Shell::Bash, Shell::Fish, Shell::Pwsh]
            .into_iter()
            .filter(|s| s.program().is_some())
            .collect()
    }

    /// The one a test about the terminal, not about a shell, runs.
    pub fn any() -> Shell {
        *Shell::integrated()
            .first()
            .expect("zsh, Bash 4.4 or later, fish or PowerShell")
    }

    pub fn says(self) -> &'static Says {
        match self {
            Shell::Pwsh => &POWERSHELL,
            _ => &POSIX,
        }
    }

    /// Whether this device has it.
    pub fn is_here(self) -> bool {
        self.program().is_some()
    }

    fn program(self) -> Option<PathBuf> {
        let candidates: &[&str] = match self {
            Shell::Zsh => &["/bin/zsh", "/usr/bin/zsh"],
            // Bash 4.4 or later marks where each command starts; macOS's
            // own bash is 3.2.
            Shell::Bash => &[
                "/opt/homebrew/bin/bash",
                "/usr/local/bin/bash",
                "/bin/bash",
                "/usr/bin/bash",
            ],
            Shell::Fish => &[
                "/opt/homebrew/bin/fish",
                "/usr/local/bin/fish",
                "/usr/bin/fish",
            ],
            Shell::Pwsh => {
                let shell = os::paths::interactive_shell();
                return (terminal::shell::kind(&shell.to_string_lossy())
                    == terminal::shell::Kind::PowerShell)
                    .then_some(shell);
            }
            Shell::NoScripts => &["C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"],
            Shell::Plain => &["/bin/sh"],
        };
        candidates
            .iter()
            .map(PathBuf::from)
            .find(|p| p.exists() && (self != Shell::Bash || bash_marks_commands(p)))
    }
}

fn bash_marks_commands(path: &Path) -> bool {
    let Ok(out) = std::process::Command::new(path)
        .args(["-c", "echo ${BASH_VERSINFO[0]} ${BASH_VERSINFO[1]}"])
        .output()
    else {
        return false;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut parts = text
        .split_whitespace()
        .map(|n| n.parse::<u32>().unwrap_or(0));
    let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    major > 4 || (major == 4 && minor >= 4)
}

pub fn timing() -> Timing {
    Timing {
        frame: Duration::from_millis(5),
        resize: Duration::from_millis(20),
        summary: Duration::from_millis(20),
        poll: Duration::from_millis(100),
        hold: Duration::from_secs(1),
        linger: Duration::from_millis(300),
        kill: Duration::from_secs(2),
    }
}

pub struct Term {
    pub dir: TempDir,
    _home: TempDir,
    task: Option<JoinHandle<io::Result<Option<i32>>>>,
}

impl Term {
    pub async fn start(shell: Shell) -> Term {
        Term::start_at(shell, "", "").await
    }

    /// Runs `shell` with `text` as the file `startup` of its home.
    pub async fn start_at(shell: Shell, startup: &str, text: &str) -> Term {
        // As amux does when it starts, so what runs here hears ⌃C.
        os::process::unblock_signals();
        let program = shell
            .program()
            .unwrap_or_else(|| panic!("no {shell:?} here"));
        let dir = tempfile::Builder::new()
            .prefix("t")
            .tempdir()
            .expect("a folder");
        let home = tempfile::tempdir().expect("a home");
        let home_path = os::fs::canonical(home.path()).expect("the home's path");
        if !startup.is_empty() {
            let file = home_path.join(startup);
            std::fs::create_dir_all(file.parent().expect("the home")).expect("its folder");
            std::fs::write(file, text).expect("a startup file");
        }
        let spec = TerminalSpec {
            root: home_path.display().to_string(),
            shell: program.display().to_string(),
            size: Some(TerminalSize { cols: 80, rows: 24 }),
            scrollback_lines: 0,
            id: Vec::new(),
        };
        agent_dir::terminal::write_spec(dir.path(), &spec).expect("the spec");
        let home_text = home_path.display().to_string();
        let mut options = Options {
            timing: timing(),
            env: vec![
                ("HOME".into(), home_text.clone()),
                ("AMUX_ZSH_ZDOTDIR".into(), home_text),
                // Where PowerShell keeps its history.
                ("APPDATA".into(), home_path.display().to_string()),
                (
                    "XDG_CONFIG_HOME".into(),
                    home_path.join(".config").display().to_string(),
                ),
            ],
        };
        // What `-ExecutionPolicy` sets, for that process alone.
        if shell == Shell::NoScripts {
            let policy = ("PSExecutionPolicyPreference".into(), "Restricted".into());
            options.env.push(policy);
        }
        let pty = terminal::pty::open().expect("a pseudo-terminal");
        let task = tokio::spawn(terminal::serve(dir.path().to_path_buf(), pty, options));
        Term {
            dir,
            _home: home,
            task: Some(task),
        }
    }

    fn sock(&self) -> PathBuf {
        self.dir.path().join(agent_dir::terminal::SOCK)
    }

    async fn connect(&self, first: terminal_connect::Of) -> LocalStream {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        let mut stream = loop {
            match local_socket::connect(&self.sock()).await {
                Ok(stream) => break stream,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                    ) && tokio::time::Instant::now() < deadline =>
                {
                    assert!(!self.finished(), "the terminal ended before it listened");
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(error) => panic!("the terminal's socket: {error}"),
            }
        };
        write_message(&mut stream, &TerminalConnect { of: Some(first) })
            .await
            .expect("saying who connects");
        stream
    }

    pub async fn view(&self, device: &str, cols: u32, rows: u32) -> View {
        self.view_with(device, cols, rows, TerminalAppearance::Dark)
            .await
    }

    pub async fn view_with(
        &self,
        device: &str,
        cols: u32,
        rows: u32,
        appearance: TerminalAppearance,
    ) -> View {
        let stream = self
            .connect(terminal_connect::Of::View(TerminalOpen {
                size: Some(TerminalSize { cols, rows }),
                appearance: appearance as i32,
                device: device.into(),
                ..Default::default()
            }))
            .await;
        let (read, write) = tokio::io::split(stream);
        View {
            read,
            write,
            screen: Vec::new(),
            marks: Vec::new(),
            last: None,
            exited: None,
            closed: false,
            auto_ack: true,
            frames: 0,
            bytes: 0,
        }
    }

    pub async fn control(&self) -> Control {
        let stream = self
            .connect(terminal_connect::Of::Control(TerminalControlHello {}))
            .await;
        let (read, write) = tokio::io::split(stream);
        Control {
            read,
            write,
            summary: None,
            exited: None,
            next_id: 1,
        }
    }

    pub fn finished(&self) -> bool {
        self.task.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Waits for the terminal to end, answering the shell's exit status.
    pub async fn wait(mut self) -> Option<i32> {
        let task = self.task.take().expect("running");
        tokio::time::timeout(PATIENCE, task)
            .await
            .expect("the terminal to end")
            .expect("the terminal's task")
            .expect("the terminal to run")
    }

    /// Ends the terminal as the daemon does, and waits for it.
    pub async fn end(self) {
        let mut control = self.control().await;
        assert!(
            control
                .request(terminal_control_request::Of::End(
                    wire::TerminalControlEnd {}
                ))
                .await
                .ended
        );
        self.wait().await;
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

pub struct View {
    read: ReadHalf<LocalStream>,
    write: WriteHalf<LocalStream>,
    screen: Vec<String>,
    marks: Vec<Option<TerminalCommandMark>>,
    last: Option<TerminalFrame>,
    exited: Option<Option<i32>>,
    closed: bool,
    pub auto_ack: bool,
    pub frames: u64,
    /// The bytes of every frame taken in.
    pub bytes: u64,
}

impl View {
    pub async fn send(&mut self, of: attach_terminal_request::Of) {
        write_message(&mut self.write, &AttachTerminalRequest { of: Some(of) })
            .await
            .expect("writing to the terminal");
    }

    pub async fn input(&mut self, of: terminal_input::Of) {
        self.send(attach_terminal_request::Of::Input(TerminalInput {
            of: Some(of),
        }))
        .await;
    }

    pub async fn type_text(&mut self, text: &str) {
        self.input(terminal_input::Of::Text(text.into())).await;
    }

    /// Acks a frame; the terminal may have closed the view since.
    pub async fn ack(&mut self, number: u64) {
        let message = AttachTerminalRequest {
            of: Some(attach_terminal_request::Of::Ack(number)),
        };
        let _ = write_message(&mut self.write, &message).await;
    }

    async fn receive(&mut self, within: Duration) -> Option<AttachTerminalResponse> {
        if self.closed {
            return None;
        }
        match tokio::time::timeout(
            within,
            read_message::<_, AttachTerminalResponse>(&mut self.read),
        )
        .await
        {
            Err(_) => None,
            Ok(Ok(Some(message))) => Some(message),
            Ok(_) => {
                self.closed = true;
                None
            }
        }
    }

    /// Takes in one message; answers whether one came within `within`.
    async fn step(&mut self, within: Duration) -> bool {
        let Some(message) = self.receive(within).await else {
            return false;
        };
        match message.of {
            Some(attach_terminal_response::Of::Frame(frame)) => {
                let number = frame.number;
                self.apply(frame);
                if self.auto_ack {
                    self.ack(number).await;
                }
            }
            Some(attach_terminal_response::Of::Exited(exited)) => {
                self.exited = Some(exited.exit_code)
            }
            Some(
                attach_terminal_response::Of::Rows(_) | attach_terminal_response::Of::Output(_),
            )
            | None => {}
        }
        true
    }

    fn apply(&mut self, frame: TerminalFrame) {
        self.frames += 1;
        self.bytes += prost::Message::encoded_len(&frame) as u64;
        let rows = frame.size.map_or(0, |s| s.rows as usize);
        if frame.full || self.screen.len() != rows {
            self.screen = vec![String::new(); rows];
            self.marks = vec![None; rows];
        }
        for row in &frame.rows {
            let y = row.y as usize;
            if y < rows {
                self.screen[y] = terminal::grid::row_text(row);
                self.marks[y] = row.mark.clone();
            }
        }
        self.last = Some(frame);
    }

    pub async fn next_frame(&mut self) -> TerminalFrame {
        let before = self.frames;
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while self.frames == before {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            assert!(
                self.step(left).await || self.frames > before,
                "no frame came"
            );
        }
        self.last().clone()
    }

    /// Whether nothing at all arrives for `quiet`.
    pub async fn quiet(&mut self, quiet: Duration) -> bool {
        self.receive(quiet).await.is_none()
    }

    /// Takes in whatever has already arrived.
    pub async fn drain(&mut self) {
        while self.step(Duration::from_millis(50)).await {}
    }

    pub async fn until(&mut self, what: &str, done: impl Fn(&View) -> bool) {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while !(self.last.is_some() && done(self)) {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() || (!self.step(left).await && self.closed) {
                panic!(
                    "waited for {what}; the screen:\n{}\nthe summary: {:?}",
                    self.text(),
                    self.last.as_ref().and_then(|f| f.summary.as_ref())
                );
            }
        }
    }

    pub async fn until_closed(&mut self) {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while !self.closed {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the view stayed open"
            );
            self.step(Duration::from_millis(200)).await;
        }
    }

    pub async fn until_exited(&mut self) -> Option<i32> {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while self.exited.is_none() {
            assert!(!self.closed, "closed without an exit");
            assert!(tokio::time::Instant::now() < deadline, "no exit came");
            self.step(Duration::from_millis(200)).await;
        }
        self.exited.flatten()
    }

    pub async fn fetch(&mut self, first: u64, count: u32) -> Vec<TerminalRow> {
        let generation = self.last().generation;
        self.send(attach_terminal_request::Of::Fetch(TerminalFetchRows {
            generation,
            first,
            count,
        }))
        .await;
        loop {
            let message = self.receive(PATIENCE).await.expect("the rows");
            match message.of {
                Some(attach_terminal_response::Of::Rows(rows)) => return rows.rows,
                Some(attach_terminal_response::Of::Frame(frame)) => {
                    let number = frame.number;
                    self.apply(frame);
                    self.ack(number).await;
                }
                _ => {}
            }
        }
    }

    pub fn last(&self) -> &TerminalFrame {
        self.last.as_ref().expect("a frame came")
    }

    pub fn summary(&self) -> TerminalSummary {
        self.last
            .as_ref()
            .and_then(|f| f.summary.clone())
            .unwrap_or_default()
    }

    pub fn size(&self) -> (u32, u32) {
        self.last
            .as_ref()
            .and_then(|f| f.size)
            .map_or((0, 0), |s| (s.cols, s.rows))
    }

    pub fn lines(&self) -> &[String] {
        &self.screen
    }

    pub fn text(&self) -> String {
        self.screen.join("\n")
    }

    pub fn marks(&self) -> impl Iterator<Item = &TerminalCommandMark> {
        self.marks.iter().flatten()
    }

    /// The history row of the screen row whose mark matches.
    pub fn marked_row(&self, matches: impl Fn(&TerminalCommandMark) -> bool) -> Option<u64> {
        let y = self
            .marks
            .iter()
            .position(|m| m.as_ref().is_some_and(&matches))?;
        Some(self.last().scrollback + y as u64)
    }
}

pub struct Control {
    read: ReadHalf<LocalStream>,
    write: WriteHalf<LocalStream>,
    summary: Option<TerminalSummary>,
    exited: Option<Option<i32>>,
    next_id: u64,
}

impl Control {
    async fn event(&mut self, within: Duration) -> Option<terminal_control_event::Of> {
        let message: TerminalControlEvent =
            tokio::time::timeout(within, read_message(&mut self.read))
                .await
                .ok()?
                .ok()??;
        let of = message.of?;
        match &of {
            terminal_control_event::Of::Summary(s) => self.summary = Some(s.clone()),
            terminal_control_event::Of::Exited(e) => self.exited = Some(e.exit_code),
            terminal_control_event::Of::Answer(_) => {}
        }
        Some(of)
    }

    pub async fn request(&mut self, of: terminal_control_request::Of) -> TerminalControlAnswer {
        let id = self.next_id;
        self.next_id += 1;
        write_message(
            &mut self.write,
            &TerminalControlRequest { id, of: Some(of) },
        )
        .await
        .expect("asking the terminal");
        let deadline = tokio::time::Instant::now() + PATIENCE;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match self.event(left).await {
                Some(terminal_control_event::Of::Answer(answer)) if answer.id == id => {
                    return answer;
                }
                Some(_) => {}
                None => panic!("no answer to request {id}"),
            }
        }
    }

    pub async fn until_summary(
        &mut self,
        done: impl Fn(&TerminalSummary) -> bool,
    ) -> TerminalSummary {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        loop {
            if let Some(summary) = &self.summary
                && done(summary)
            {
                return summary.clone();
            }
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if self.event(left).await.is_none() {
                panic!("waited for a summary; the last: {:?}", self.summary);
            }
        }
    }

    pub async fn until_exited(&mut self) -> Option<i32> {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while self.exited.is_none() {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            assert!(self.event(left).await.is_some(), "no exit came");
        }
        self.exited.flatten()
    }
}
