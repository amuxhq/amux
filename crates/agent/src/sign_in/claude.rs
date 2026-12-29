//! Claude's year-long token, from `claude setup-token` on a pseudo-terminal
//! nobody sees. It opens the browser itself where there is one; the page is
//! shown as well, for where there is none, and ends in a code to paste.
//! Neither this nor the token touches the computer's own sign-in.

use std::path::Path;
use std::time::Duration;

use sign_ins::screen::ClaudeScreen;
use terminal::pty::{self, Pty};
use tokio::sync::{mpsc, oneshot};
use wire::shared_sign_in::SignIn;
use wire::{ProgramSignInPage, SharedSignIn};

use super::{From, Person, lasting, not_started, now_ms};

/// Wide enough that no version breaks the token across lines.
const COLUMNS: u16 = 500;
/// How long the token lasts, as the program says when it makes one.
const YEAR_MS: i64 = 365 * 24 * 60 * 60 * 1000;
/// How long a person has: as long as Codex and GitHub give them.
const PATIENCE: Duration = Duration::from_secs(15 * 60);
/// Between a pasted code and Enter, so that Claude reads them as two keys
/// rather than a pasted line break.
const BEFORE_ENTER: Duration = Duration::from_millis(100);

pub(super) async fn sign_in(
    command: &Path,
    from: From,
    person: &mut Person,
) -> Result<SharedSignIn, String> {
    // With a key in its environment Claude uses that and not a sign-in, so a
    // sandbox does what this computer does.
    let key = std::env::var("ANTHROPIC_API_KEY").ok();
    if let (Some(key), From::Held | From::Either) = (key.filter(|key| !key.is_empty()), from) {
        return Ok(lasting(SignIn::ApiKey(key)));
    }
    if from == From::Held {
        return Err("Claude's token is made by a person.".to_owned());
    }
    tokio::time::timeout(PATIENCE, new_token(command, person))
        .await
        .unwrap_or_else(|_| Err("The sign-in took too long.".to_owned()))
}

async fn new_token(command: &Path, person: &mut Person) -> Result<SharedSignIn, String> {
    let mut setup = portable_pty::CommandBuilder::new(command);
    setup.arg("setup-token");
    setup.env("TERM", "xterm-256color");
    for name in crate::claude::launch::CHILD_SESSION_ENV_SCRUB {
        setup.env_remove(name);
    }
    if let Ok(folder) = std::env::current_dir() {
        setup.cwd(folder);
    }
    let (output, mut drawn) = mpsc::channel(16);
    let (ended, _) = oneshot::channel();
    let terminal = Ended(
        pty::open()
            .and_then(|pair| {
                Pty::start(pair, setup, COLUMNS, 50, output, |code| {
                    let _ = ended.send(code);
                })
            })
            .map_err(|error| not_started("Claude", &error))?,
    );
    let mut screen = ClaudeScreen::default();
    let mut shown = ProgramSignInPage::default();
    loop {
        tokio::select! {
            bytes = drawn.recv() => {
                let Some(bytes) = bytes else {
                    let words = screen.last_words();
                    return Err(words.unwrap_or_else(|| "Claude ended without a token.".into()));
                };
                screen.draw(&bytes);
                if let Some(token) = screen.token() {
                    return Ok(SharedSignIn {
                        ends_at_ms: Some(now_ms() + YEAR_MS),
                        ..lasting(SignIn::Token(token.to_owned()))
                    });
                }
                let page = ProgramSignInPage {
                    url: screen.page().unwrap_or_default().to_owned(),
                    wants_answer: true,
                    said: screen.refused().unwrap_or_default(),
                    ..Default::default()
                };
                if !page.url.is_empty() && page != shown {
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
}

/// The program goes with whatever stopped listening to it.
struct Ended(Pty);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.kill();
    }
}
