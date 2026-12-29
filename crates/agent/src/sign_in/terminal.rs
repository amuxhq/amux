//! Running a program's sign-in on a pseudo-terminal nobody sees, and showing
//! its person what it asks for.

use std::time::Duration;

use portable_pty::CommandBuilder;
use sign_ins::screen::Screen;
use terminal::pty::{self, Pty};
use tokio::sync::{mpsc, oneshot};
use wire::ProgramSignInPage;

use super::{Person, not_started};

/// Wide enough that no version breaks an address or a token across lines.
const COLUMNS: u16 = 2000;
/// How long a person has: as long as Codex and GitHub give them.
const PATIENCE: Duration = Duration::from_secs(15 * 60);
/// Between a pasted code and Enter, so that a program reads them as two keys
/// rather than a pasted line break.
const BEFORE_ENTER: Duration = Duration::from_millis(100);

/// What opens nothing when a program is told it is the browser.
const NO_BROWSER: &str = match cfg!(windows) {
    true => "rundll32.exe",
    false => "/usr/bin/true",
};

/// How a program's sign-in is run.
pub(super) struct Runs<'a> {
    pub(super) name: &'a str,
    pub(super) command: CommandBuilder,
    /// Its page may end with a code to bring back.
    pub(super) wants_answer: bool,
    /// Its page asks for a code, which is waited for.
    pub(super) gives_code: bool,
    /// It opens the page itself.
    pub(super) opens: bool,
}

/// Runs it until `seen` finds something on its screen, answered as such, or it
/// ends well, which is none.
pub(super) async fn run<T>(
    runs: Runs<'_>,
    person: &mut Person,
    seen: impl Fn(&Screen) -> Option<T>,
) -> Result<Option<T>, String> {
    tokio::time::timeout(PATIENCE, answered(runs, person, seen))
        .await
        .unwrap_or_else(|_| Err("The sign-in took too long.".to_owned()))
}

async fn answered<T>(
    runs: Runs<'_>,
    person: &mut Person,
    seen: impl Fn(&Screen) -> Option<T>,
) -> Result<Option<T>, String> {
    let Runs {
        name, mut command, ..
    } = runs;
    command.env("TERM", "xterm-256color");
    // Its page is opened in front of its person, who may be anywhere.
    if !runs.opens {
        command.env("BROWSER", NO_BROWSER);
    }
    if let Ok(folder) = std::env::current_dir() {
        command.cwd(folder);
    }
    let (output, mut drawn) = mpsc::channel(16);
    let (ends, ended) = oneshot::channel();
    let terminal = Ended(
        pty::open()
            .and_then(|pair| {
                Pty::start(pair, command, COLUMNS, 50, output, |code| {
                    let _ = ends.send(code);
                })
            })
            .map_err(|error| not_started(name, &error))?,
    );
    let mut screen = Screen::default();
    let mut shown = ProgramSignInPage::default();
    loop {
        tokio::select! {
            bytes = drawn.recv() => {
                let Some(bytes) = bytes else { break };
                screen.draw(&bytes);
                if let Some(found) = seen(&screen) {
                    return Ok(Some(found));
                }
                let page = ProgramSignInPage {
                    url: screen.page().unwrap_or_default().to_owned(),
                    code: match runs.gives_code {
                        true => screen.code().unwrap_or_default(),
                        false => String::new(),
                    },
                    wants_answer: runs.wants_answer,
                    said: screen.refused().unwrap_or_default(),
                    opened: runs.opens,
                };
                let whole = !page.url.is_empty() && !(runs.gives_code && page.code.is_empty());
                if whole && page != shown {
                    shown = page;
                    person.show(shown.clone()).await?;
                }
            }
            answer = person.answer() => {
                let answer = answer?;
                screen.answered();
                shown.said.clear();
                terminal.0.write(answer.trim().as_bytes().to_vec());
                tokio::time::sleep(BEFORE_ENTER).await;
                terminal.0.write(b"\r".to_vec());
            }
        }
    }
    match ended.await {
        Ok(Some(0)) => Ok(None),
        _ => {
            let words = screen.last_words();
            Err(words.unwrap_or_else(|| format!("{name} ended without signing in.")))
        }
    }
}

/// The program goes with whatever stopped listening to it.
struct Ended(Pty);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.kill();
    }
}
