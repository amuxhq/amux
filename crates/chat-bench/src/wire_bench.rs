//! The daemon's wire: the bytes a client receives opening a chat on its own
//! host and on a copy (a paired host holding the chat's owner's agents),
//! the bytes the link between the hosts carries for the copy, and what a
//! copy needs to catch up after three heavy turns it missed. Measured as
//! bytes on the profile's socket and on the link, whatever the calls are.
//!
//! A copy keeps itself up to date with the agents of the host it is linked
//! to before anyone opens a chat there, so what it costs to hold a chat is
//! what its link carries to bring it up to date, more than what opening
//! it then adds. Each size of chat is played on a net of its own with the
//! link cut, and both are measured: the link's bytes when it comes back,
//! and the bytes of opening the chat on each host after.

use std::time::{Duration, Instant};

use anyhow::Result;
use net_harness::door::Control;
use test_chats::Chat;
use test_chats::bench::{Point, Recorder};

use crate::proxy::Counted;
use crate::screen::{Screen, ms};
use crate::served::{Agent, Served};
use crate::tui_bench::last_mark;

const OPEN_PATIENCE: Duration = Duration::from_secs(90);
/// The link between the hosts carries a little of its own (keepalives,
/// acknowledgements) whatever the chat does; a count is read once neither
/// it nor the client's socket has moved for this long.
const QUIET: Duration = Duration::from_secs(1);

/// The sizes the curve is taken at: the short chat, two prefixes of the
/// long one, the long one, and one twice as long, past the tail a copy
/// holds (48 entries), where a copy's catch-up stops growing.
const CURVE: [usize; 5] = [5, 20, 40, 80, 160];

pub async fn run(recorder: &mut Recorder) -> Result<()> {
    let long = test_chats::long();
    for turns in CURVE {
        let (name, chat) = match turns {
            5 => ("short".to_owned(), test_chats::short()),
            80 => ("long".to_owned(), long.clone()),
            turns if turns > long.turns.len() => {
                let name = format!("long-{turns}");
                (
                    name.clone(),
                    test_chats::generate(&name, test_chats::SEED, turns),
                )
            }
            turns => {
                let name = format!("long-{turns}");
                (name.clone(), long.prefix(&name, turns))
            }
        };
        size(recorder, &name, &chat).await?;
    }
    Ok(())
}

/// One chat on a net of its own: the copy brought up to date with it, the
/// chat opened on its host and on the copy, and for the long chat the
/// copy's catch-up after three heavy turns.
async fn size(recorder: &mut Recorder, name: &str, chat: &Chat) -> Result<()> {
    let catch_up = test_chats::catch_up();
    let with_catch_up = name == "long";
    let mut parts = vec![chat.clone()];
    if with_catch_up {
        parts.push(catch_up.clone());
    }
    let mut served = Served::start(
        &["desk", "laptop"],
        &[("desk", "laptop")],
        &[Agent::new(name, "desk", parts)],
    )?;
    let id = served.agent_id(name)?;
    let mark = last_mark(chat);
    let desk_socket = served.profile_socket("desk").await?;
    let laptop_socket = served.profile_socket("laptop").await?;
    let desk = served.host("desk")?.host_id.as_bytes().to_vec();
    let laptop = served.host("laptop")?.host_id.as_bytes().to_vec();

    // The copy, watching the fleet, brought up to date with a chat it last
    // saw empty.
    let copy_proxy = Counted::start(&laptop_socket)?;
    let mut copy = Screen::connect(&copy_proxy.path, laptop.clone()).await?;
    copy.until("the copy's fleet to list the chat", OPEN_PATIENCE, |s| {
        s.lists(&id)
    })
    .await?;
    cut(&mut served)?;
    let played = served.play(name, chat, 0)?;
    eprintln!("wire: played {name} in {played:.1} s");
    restore(&mut served)?;
    settle_with_link(&mut copy, &copy_proxy, &mut served).await?;
    let copy_sync = served.link_carried("desk", "laptop")? as f64;
    recorder.add(
        &format!("copy up to date with {name}"),
        "link bytes",
        copy_sync,
        "bytes",
    );

    // Opened on its own host.
    let proxy = Counted::start(&desk_socket)?;
    let mut screen = Screen::connect(&proxy.path, desk.clone()).await?;
    screen
        .until("the fleet to list the chat", OPEN_PATIENCE, |s| {
            s.lists(&id)
        })
        .await?;
    screen
        .settle(|| proxy.received(), QUIET, Duration::from_secs(10))
        .await;
    let before = proxy.received();
    screen.open(&id);
    screen
        .until("the chat's newest turn", OPEN_PATIENCE, |s| s.shows(&mark))
        .await?;
    screen
        .settle(|| proxy.received(), QUIET, Duration::from_secs(30))
        .await;
    let this_node = (proxy.received() - before) as f64;
    recorder.add(
        &format!("open on this node {name}"),
        "bytes received",
        this_node,
        "bytes",
    );
    drop(screen);
    drop(proxy);

    // Opened on the copy.
    copy.settle(|| copy_proxy.received(), QUIET, Duration::from_secs(10))
        .await;
    let (link_before, before, began) = (
        served.link_carried("desk", "laptop")?,
        copy_proxy.received(),
        Instant::now(),
    );
    copy.open(&id);
    let drawn = copy
        .until("the chat's newest turn on the copy", OPEN_PATIENCE, |s| {
            s.shows(&mark)
        })
        .await?;
    settle_with_link(&mut copy, &copy_proxy, &mut served).await?;
    let copy_link = (served.link_carried("desk", "laptop")? - link_before) as f64;
    let copy_client = (copy_proxy.received() - before) as f64;
    let case = format!("open on a copy {name}");
    recorder.add(&case, "link bytes", copy_link, "bytes");
    recorder.add(&case, "bytes received", copy_client, "bytes");
    recorder.add(&case, "time to drawn frame", ms(drawn - began), "ms");
    recorder.point(Point {
        turns: chat.turns.len(),
        items: chat.items(),
        chat_bytes: chat.bytes(),
        this_node,
        copy_link: copy_sync + copy_link,
        copy_client,
    });

    if with_catch_up {
        // The long chat open on the copy, the link cut, three heavy turns
        // played on the desk, the link back.
        let catch_up_mark = last_mark(&catch_up);
        cut(&mut served)?;
        served.play(name, &catch_up, chat.turns.len())?;
        let before = copy_proxy.received();
        let began = Instant::now();
        restore(&mut served)?;
        let drawn = copy
            .until("the copy to catch up", OPEN_PATIENCE, |s| {
                s.shows(&catch_up_mark)
            })
            .await?;
        settle_with_link(&mut copy, &copy_proxy, &mut served).await?;
        let case = "copy catch-up after 3 heavy turns";
        recorder.add(
            case,
            "link bytes",
            served.link_carried("desk", "laptop")? as f64,
            "bytes",
        );
        recorder.add(
            case,
            "bytes received",
            (copy_proxy.received() - before) as f64,
            "bytes",
        );
        recorder.add(case, "time to caught up", ms(drawn - began), "ms");
        recorder.note(format!(
            "catch-up turns: {} items, {} KB",
            catch_up.items(),
            catch_up.bytes() / 1_000
        ));
    }
    drop(copy);
    drop(copy_proxy);
    served.shutdown()
}

fn cut(served: &mut Served) -> Result<()> {
    served.call(Control::Sever {
        a: "desk".to_owned(),
        b: "laptop".to_owned(),
    })?;
    Ok(())
}

/// Brings the link back; its byte count starts again from nothing.
fn restore(served: &mut Served) -> Result<()> {
    served.call(Control::Restore {
        a: "desk".to_owned(),
        b: "laptop".to_owned(),
    })?;
    Ok(())
}

/// Runs the client until neither its socket nor the link has moved for
/// [`QUIET`].
async fn settle_with_link(screen: &mut Screen, proxy: &Counted, served: &mut Served) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(30);
    let mut last = (proxy.received(), served.link_carried("desk", "laptop")?);
    let mut since = Instant::now();
    while Instant::now() < end {
        screen
            .next(Instant::now() + Duration::from_millis(200))
            .await;
        let now = (proxy.received(), served.link_carried("desk", "laptop")?);
        // A few hundred bytes a second is the link keeping itself alive,
        // not the chat.
        let moved = now.0 != last.0 || now.1.saturating_sub(last.1) > 2_000;
        if moved {
            since = Instant::now();
        } else if since.elapsed() >= QUIET {
            return Ok(());
        }
        last = now;
    }
    Ok(())
}
