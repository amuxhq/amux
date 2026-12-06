//! The event loop: wait for a key, a driver's change signal, a finished
//! task or the next tick, then draw once. It redraws on change and never
//! on a clock, except while something on screen moves with time.

use std::io;

use anyhow::Result;
use client::{Client, SystemClock};
use crossterm::event::EventStream;
use futures_util::StreamExt as _;
use ratatui::Terminal;
use ratatui::backend::{Backend as _, ClearType};
use tokio::sync::watch;
use ui_runtime::Fleet;

use crate::app::{App, Flow, TuiConfig};
use crate::dotted::DottedBackend;
use crate::terminal::TerminalGuard;

/// Runs the terminal client on `client`'s node until the person quits.
/// With the installation's front door, it also runs onboarding and the
/// settings screen.
pub async fn run(
    client: Client,
    config: TuiConfig,
    desk: Option<crate::app::DeskConfig>,
) -> Result<()> {
    let fleet = Fleet::connect(client.clone(), SystemClock).await?;
    let mut app = App::new(client, fleet, config);
    if let Some(desk) = desk {
        app = app.with_desk(desk);
    }
    session(&mut app).await?;
    let closing = app.desk_closing();
    app.keep_drafts().await;
    closing.await;
    Ok(())
}

/// The next input event if one is already waiting, without waiting for
/// one. A zero timeout still polls the stream once, with this task's own
/// waker, so nothing is lost when none is ready.
pub async fn ready(events: &mut EventStream) -> Option<io::Result<crossterm::event::Event>> {
    tokio::time::timeout(std::time::Duration::ZERO, events.next())
        .await
        .ok()
        .flatten()
}

/// The client on the alternate screen, until the person quits.
async fn session(app: &mut App) -> Result<()> {
    let guard = TerminalGuard::enter()?;
    let mut terminal = Terminal::new(DottedBackend::new(io::stdout()))?;
    // A fresh terminal's buffers are blank, so a blank screen matches them.
    // `Terminal::clear` would also ask the terminal where its cursor is and
    // fail if no reply comes in time.
    terminal.backend_mut().clear_region(ClearType::All)?;
    let mut events = EventStream::new();
    let mut fleet_changed = app.fleet.changed();
    // The receiver sees only changes after it: a first chat whose row
    // arrived before the client began opens from what is already there.
    app.fleet_changed();
    let mut chat: Option<(Vec<u8>, watch::Receiver<()>)> = None;
    loop {
        app.housekeep();
        let open = app.chat.as_ref().map(|chat| chat.view.agent_id.clone());
        if chat.as_ref().map(|(id, _)| id) != open.as_ref() {
            chat = app
                .chat
                .as_ref()
                .map(|open| (open.view.agent_id.clone(), open.session.changed()));
        }
        crate::terminal::write_begin_frame(terminal.backend_mut())?;
        terminal.draw(|frame| app.draw(frame))?;
        app.fetch_thumbnails();
        crate::terminal::write_end_frame(terminal.backend_mut())?;
        let tick = app.next_tick();
        let flow = tokio::select! {
            event = events.next() => match event {
                Some(Ok(event)) => {
                    let mut flow = app.input(event);
                    // Whatever input is already waiting (a trackpad's burst
                    // of wheel events) applies before the one redraw.
                    while matches!(flow, Flow::Continue)
                        && let Some(event) = ready(&mut events).await
                    {
                        flow = app.input(event?);
                    }
                    flow
                }
                Some(Err(error)) => return Err(error.into()),
                None => Flow::Quit,
            },
            changed = fleet_changed.changed() => {
                if changed.is_err() {
                    Flow::Quit
                } else {
                    app.fleet_changed();
                    Flow::Continue
                }
            }
            _ = async {
                match chat.as_mut() {
                    Some((_, changed)) => { let _ = changed.changed().await; }
                    None => std::future::pending::<()>().await,
                }
            } => Flow::Continue,
            Some(event) = app.receiver.recv() => app.event(event),
            _ = async {
                match tick {
                    Some(at) => tokio::time::sleep_until(at.into()).await,
                    None => std::future::pending::<()>().await,
                }
            } => {
                app.tick();
                Flow::Continue
            }
        };
        if let Flow::Quit = flow {
            break;
        }
    }
    drop(events);
    drop(terminal);
    guard.restore();
    Ok(())
}
