//! Codex's sign-in, from Codex's own server: this computer's, or a pass for
//! sandboxes.
//!
//! Codex keeps two things: the pass, good for about ten days, and what gets
//! the next one, which changes each time it is used. The second never leaves
//! the computer it was made on: a machine that used a copy of it would sign
//! the first out. So this asks Codex for the pass and is never told the rest.

use std::path::Path;
use std::time::Duration;

use codex_protocol::client::{AccountLoginStartParams, AccountReadParams, GetAuthStatusParams};
use codex_protocol::server::{AccountLoginStartResponse, AccountReadResponse, AuthStatusResponse};
use codex_protocol::{ClientRequest, ServerMessage, ServerNotification};
use sign_ins::pass::{self, Pass};
use wire::shared_sign_in::SignIn;
use wire::{ProgramSignInPage, SharedSignIn};

use super::{From, Person, SignedIn, folder, lasting, now_ms};
use crate::catalogue::CodexProbe;

/// How long Codex has to say what it holds, getting the next pass from
/// OpenAI included.
const PATIENCE: Duration = Duration::from_secs(60);

pub(super) async fn sign_in(command: &Path, from: From, person: &mut Person) -> SignedIn {
    if from == From::Here {
        let mut codex = CodexProbe::start(command)?;
        let signed_in = log_in(&mut codex, person).await;
        codex.end().await;
        return signed_in.map(|()| None);
    }
    if from != From::New {
        let mut codex = CodexProbe::start(command)?;
        let held = tokio::time::timeout(PATIENCE, held(&mut codex)).await;
        codex.end().await;
        let held = held.unwrap_or_else(|_| Err("Codex took too long to answer.".to_owned()))?;
        match held {
            Some(sign_in) => return Ok(Some(sign_in)),
            None if from == From::Held => return Err("Codex is signed out here.".to_owned()),
            None => {}
        }
    }
    // A home of its own, so this machine's Codex is left as it is, and what
    // would get the next pass goes with the folder. It is not signed out
    // of: that would end the pass too.
    let home = folder("Codex")?;
    let mut codex = CodexProbe::start_in(command, Some(home.path()))?;
    let signed_in = new_pass(&mut codex, person).await;
    codex.end().await;
    signed_in.map(Some)
}

/// What this computer's Codex is signed in with, a pass past its half got
/// afresh first; none signed out.
async fn held(codex: &mut CodexProbe) -> Result<Option<SharedSignIn>, String> {
    codex.initialize().await?;
    let mut status = status(codex).await?;
    if let Some(pass) = status.auth_token.as_deref().and_then(Pass::of)
        && now_ms() >= pass.renew_at_ms()
    {
        let read = ClientRequest::AccountRead(AccountReadParams {
            refresh_token: Some(true),
            ..Default::default()
        });
        let _: AccountReadResponse = codex.ask(read).await?;
        status = self::status(codex).await?;
    }
    of(status)
}

async fn new_pass(codex: &mut CodexProbe, person: &mut Person) -> Result<SharedSignIn, String> {
    log_in(codex, person).await?;
    let status = status(codex).await?;
    of(status)?.ok_or_else(|| "Codex signed in and gave no pass.".to_owned())
}

async fn log_in(codex: &mut CodexProbe, person: &mut Person) -> Result<(), String> {
    codex.initialize().await?;
    let start = ClientRequest::AccountLoginStart(AccountLoginStartParams {
        kind: "chatgptDeviceCode".into(),
        extra: Default::default(),
    });
    let page: AccountLoginStartResponse = codex.ask(start).await?;
    person
        .show(ProgramSignInPage {
            url: page.verification_url,
            code: page.user_code,
            ..Default::default()
        })
        .await?;
    tokio::select! {
        completed = completed(codex) => completed,
        why = person.gone() => Err(why),
    }
}

/// Waits for the sign-in to end, which it does by itself when the person
/// takes longer than OpenAI allows.
async fn completed(codex: &mut CodexProbe) -> Result<(), String> {
    loop {
        let Some(ServerMessage::Notification { notification, .. }) = codex.heard().await? else {
            continue;
        };
        if let ServerNotification::AccountLoginCompleted(completed) = notification {
            let why = completed.error.filter(|why| !why.is_empty());
            return match completed.success {
                true => Ok(()),
                false => Err(why.unwrap_or_else(|| "Codex was not signed in.".to_owned())),
            };
        }
    }
}

async fn status(codex: &mut CodexProbe) -> Result<AuthStatusResponse, String> {
    codex
        .ask(ClientRequest::GetAuthStatus(GetAuthStatusParams {
            include_token: Some(true),
            refresh_token: Some(false),
            ..Default::default()
        }))
        .await
}

fn of(status: AuthStatusResponse) -> Result<Option<SharedSignIn>, String> {
    let (Some(method), Some(secret)) = (status.auth_method, status.auth_token) else {
        return Ok(None);
    };
    if method == "apikey" {
        return Ok(Some(lasting(SignIn::ApiKey(secret))));
    }
    match (Pass::of(&secret), pass::file(&secret)) {
        (Some(pass), Some(file)) => Ok(Some(SharedSignIn {
            ends_at_ms: Some(pass.ends_ms),
            account: pass.email,
            ..lasting(SignIn::Pass(file))
        })),
        _ => Err(format!(
            "Codex is signed in with {method}, which amux cannot share."
        )),
    }
}
