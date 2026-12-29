//! `amux internal sign-in`: what a sandbox may have of Claude's, Codex's or
//! GitHub's sign-in, from the program itself.
//!
//! Each vendor's own program does the signing in, so the person only ever
//! meets the vendor's page, and amux never makes the exchange. The daemon
//! starts this helper and speaks with it on its standard streams: out come
//! [`SignInProgramResponse`]s, framed as on an agent's control socket, the
//! last with the sign-in or why there is none; in go the person's answers, a
//! line each. The end of its input is the person giving up.

mod claude;
mod codex;
mod github;

use tokio::io::{AsyncBufReadExt as _, BufReader, Lines, Stdin, Stdout};
use wire::program_sign_in_card::State;
use wire::shared_sign_in::SignIn;
use wire::{ProgramSignInCard, ProgramSignInPage, SharedSignIn, SignInProgramResponse};

/// Which sign-in is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// The one this computer has, its person asked nothing.
    Held,
    /// A new one, kept apart from any this machine has.
    New,
    /// This computer's, and a new one where it has none.
    Either,
}

pub fn main(program: &str, command: &str, from: From) -> i32 {
    let _family = crate::Family::contain_self();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("amux sign-in: {error}");
            return 1;
        }
    };
    let told = runtime.block_on(async {
        let mut person = Person {
            answers: BufReader::new(tokio::io::stdin()).lines(),
            cards: tokio::io::stdout(),
        };
        let command = crate::program::find(command, &Default::default());
        let signed_in = match program {
            sign_ins::CLAUDE => claude::sign_in(&command, from, &mut person).await,
            sign_ins::CODEX => codex::sign_in(&command, from, &mut person).await,
            sign_ins::GITHUB => github::sign_in(&command, from, &mut person).await,
            other => Err(format!("amux does not know how to sign {other} in")),
        };
        person.told(signed_in).await
    });
    // A read of the standard input nobody will finish is left behind.
    runtime.shutdown_background();
    match told {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("amux sign-in: {error}");
            1
        }
    }
}

/// The person signing in, over the daemon.
struct Person {
    answers: Lines<BufReader<Stdin>>,
    cards: Stdout,
}

impl Person {
    async fn show(&mut self, page: ProgramSignInPage) -> Result<(), String> {
        self.say(State::Page(page), None).await
    }

    async fn say(&mut self, state: State, sign_in: Option<SharedSignIn>) -> Result<(), String> {
        let response = SignInProgramResponse {
            card: Some(ProgramSignInCard { state: Some(state) }),
            sign_in,
        };
        agent_dir::write_message(&mut self.cards, &response)
            .await
            .map_err(|error| format!("showing a card: {error}"))
    }

    async fn told(&mut self, signed_in: Result<SharedSignIn, String>) -> Result<(), String> {
        match signed_in {
            Ok(sign_in) => self.say(State::Done(true), Some(sign_in)).await,
            Err(why) => self.say(State::Failed(why), None).await,
        }
    }

    /// The next thing the person typed. Safe to drop while it waits.
    async fn answer(&mut self) -> Result<String, String> {
        match self.answers.next_line().await {
            Ok(Some(answer)) => Ok(answer),
            _ => Err("The sign-in was given up.".to_owned()),
        }
    }

    /// Waits for the person to give up on a page that asks for nothing back.
    async fn gone(&mut self) -> String {
        loop {
            if let Err(gave_up) = self.answer().await {
                return gave_up;
            }
        }
    }
}

/// Why `name` could not be started, for the person who asked.
fn not_started(name: &str, error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => format!("{name} is not installed here."),
        _ => format!("{name} could not be started: {error}"),
    }
}

/// A sign-in that ends at no time it says.
fn lasting(sign_in: SignIn) -> SharedSignIn {
    SharedSignIn {
        sign_in: Some(sign_in),
        ..Default::default()
    }
}

fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}
