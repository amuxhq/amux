//! The terminal client's chat benchmarks: the benchmark chats on a served
//! host, opened, switched, scrolled, unfolded and streamed into by the
//! client in this process over its profile's socket.

use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use crossterm::event::{KeyCode, KeyModifiers};
use net_harness::door::Control;
use test_chats::Chat;
use test_chats::bench::Recorder;

use crate::proxy::Counted;
use crate::screen::{HEIGHT, Screen, ms};
use crate::served::{Agent, Served};

/// How long a chat may take to open before the run is called stuck.
const OPEN_PATIENCE: Duration = Duration::from_secs(60);
/// The pages scrolled back through.
const PAGES: usize = 30;
/// A frame's budget at 60 Hz.
const FRAME_BUDGET: Duration = Duration::from_micros(16_700);

pub async fn run(recorder: &mut Recorder) -> Result<()> {
    let short = test_chats::short();
    let long = test_chats::long();
    let stream = Chat {
        name: "stream".to_owned(),
        seed: test_chats::SEED,
        turns: vec![test_chats::stream()],
    };
    let mut served = Served::start(
        &["desk"],
        &[],
        &[
            Agent::new("short", "desk", vec![short.clone()]),
            Agent::new("long", "desk", vec![long.clone(), stream.clone()]),
        ],
    )?;
    let played = served.play("short", &short, 0)? + served.play("long", &long, 0)?;
    eprintln!("tui: played the chats in {played:.1} s");
    recorder.note(format!(
        "chats: short {} turns, {} items, {} KB; long {} turns, {} items, {} KB",
        short.turns.len(),
        short.items(),
        short.bytes() / 1_000,
        long.turns.len(),
        long.items(),
        long.bytes() / 1_000
    ));
    let socket = served.profile_socket("desk").await?;
    let desk = served.host("desk")?.host_id.as_bytes().to_vec();
    let chats = [
        ("long", served.agent_id("long")?, last_mark(&long)),
        ("short", served.agent_id("short")?, last_mark(&short)),
    ];

    // Cold: a client that has opened nothing yet.
    let mut kept = None;
    for (name, id, mark) in &chats {
        let proxy = Counted::start(&socket)?;
        let mut screen = Screen::connect(&proxy.path, desk.clone()).await?;
        screen
            .until("the fleet to list the chat", OPEN_PATIENCE, |s| s.lists(id))
            .await?;
        screen
            .settle(
                || proxy.received(),
                Duration::from_millis(500),
                Duration::from_secs(10),
            )
            .await;
        let case = format!("open cold {name}");
        let (before, sent, began) = (proxy.received(), proxy.sent(), Instant::now());
        screen.open(id);
        let drawn = screen
            .until("the chat's newest turn", OPEN_PATIENCE, |s| s.shows(mark))
            .await?;
        screen.keep(&case.replace(' ', "-"));
        recorder.add(&case, "time to drawn frame", ms(drawn - began), "ms");
        recorder.add(
            &case,
            "longest main-thread stretch",
            ms(screen.stretch_since(began)),
            "ms",
        );
        recorder.add(
            &case,
            "bytes received by the drawn frame",
            (proxy.received() - before) as f64,
            "bytes",
        );
        screen
            .settle(
                || proxy.received(),
                Duration::from_secs(1),
                Duration::from_secs(20),
            )
            .await;
        recorder.add(
            &case,
            "bytes received",
            (proxy.received() - before) as f64,
            "bytes",
        );
        recorder.add(&case, "bytes sent", (proxy.sent() - sent) as f64, "bytes");
        if *name == "long" {
            if let Ok(mem) = os::system::process_memory(std::process::id()) {
                recorder.add(
                    &case,
                    "memory footprint",
                    mem.bytes as f64 / (1024.0 * 1024.0),
                    "MiB",
                );
            }
            kept = Some((proxy, screen));
        }
    }
    let (proxy, mut screen) = kept.context("the long chat's client")?;
    let [(_, long_id, long_mark), (_, short_id, short_mark)] = &chats;

    // Warm: opened before by this client and kept, left for home, opened
    // again.
    screen.home();
    screen.open(short_id);
    screen
        .until("the short chat", OPEN_PATIENCE, |s| s.shows(short_mark))
        .await?;
    for (name, id, mark) in [
        ("long", long_id, long_mark),
        ("short", short_id, short_mark),
    ] {
        screen.home();
        screen
            .settle(
                || proxy.received(),
                Duration::from_millis(500),
                Duration::from_secs(10),
            )
            .await;
        let case = format!("open warm {name}");
        let (before, began) = (proxy.received(), Instant::now());
        screen.open(id);
        let drawn = screen
            .until("the chat's newest turn", OPEN_PATIENCE, |s| s.shows(mark))
            .await?;
        recorder.add(&case, "time to drawn frame", ms(drawn - began), "ms");
        recorder.add(
            &case,
            "longest main-thread stretch",
            ms(screen.stretch_since(began)),
            "ms",
        );
        screen
            .settle(
                || proxy.received(),
                Duration::from_secs(1),
                Duration::from_secs(20),
            )
            .await;
        recorder.add(
            &case,
            "bytes received",
            (proxy.received() - before) as f64,
            "bytes",
        );
    }

    // Switch: from one open chat straight to the other, both ways.
    for (case, id, mark) in [
        ("switch short to long", long_id, long_mark),
        ("switch long to short", short_id, short_mark),
    ] {
        screen
            .settle(
                || proxy.received(),
                Duration::from_millis(500),
                Duration::from_secs(10),
            )
            .await;
        let began = Instant::now();
        screen.open(id);
        let drawn = screen
            .until("the other chat", OPEN_PATIENCE, |s| s.shows(mark))
            .await?;
        recorder.add(case, "time to drawn frame", ms(drawn - began), "ms");
        recorder.add(
            case,
            "longest main-thread stretch",
            ms(screen.stretch_since(began)),
            "ms",
        );
    }

    screen.open(long_id);
    screen
        .until("the long chat", OPEN_PATIENCE, |s| s.shows(long_mark))
        .await?;
    screen
        .settle(
            || proxy.received(),
            Duration::from_secs(1),
            Duration::from_secs(20),
        )
        .await;
    scroll_back(recorder, &mut screen, &proxy).await?;
    screen.press(KeyCode::End, KeyModifiers::CONTROL);
    screen
        .until("the newest turn again", OPEN_PATIENCE, |s| {
            s.shows(long_mark)
        })
        .await?;
    open_fold(recorder, &mut screen).await?;
    screen.press(KeyCode::End, KeyModifiers::CONTROL);
    screen
        .until("the newest turn again", OPEN_PATIENCE, |s| {
            s.shows(long_mark)
        })
        .await?;
    screen
        .settle(
            || proxy.received(),
            Duration::from_secs(1),
            Duration::from_secs(20),
        )
        .await;
    idle_open(recorder, &mut screen).await;
    stream_into(recorder, &mut screen, &mut served, &stream).await?;
    drop(screen);
    drop(proxy);
    served.shutdown()
}

/// Case 4: page older from the newest turn, `PAGES` times, each page timed
/// from the key to the first frame that moved.
async fn scroll_back(recorder: &mut Recorder, screen: &mut Screen, proxy: &Counted) -> Result<()> {
    let case = "scroll back long";
    let began = Instant::now();
    let before = proxy.received();
    let mut pages = Vec::new();
    for _ in 0..PAGES {
        let shown = screen.rows().to_vec();
        let pressed = Instant::now();
        screen.press(KeyCode::PageUp, KeyModifiers::NONE);
        match screen
            .until("the page to move", Duration::from_secs(10), |s| {
                s.rows() != shown
            })
            .await
        {
            Ok(moved) => pages.push(moved - pressed),
            // The top of what the chat can show.
            Err(_) => break,
        }
    }
    let times: Vec<f64> = pages.iter().map(|page| ms(*page)).collect();
    recorder.add(case, "pages", times.len() as f64, "count");
    recorder.add(
        case,
        "time per page",
        test_chats::bench::median(&times),
        "ms",
    );
    recorder.add(
        case,
        "slowest page",
        times.iter().copied().fold(0.0, f64::max),
        "ms",
    );
    recorder.add(
        case,
        "longest main-thread stretch",
        ms(screen.stretch_since(began)),
        "ms",
    );
    recorder.add(
        case,
        "bytes received",
        (proxy.received() - before) as f64,
        "bytes",
    );
    Ok(())
}

/// Case 5: open the newest folded thing on screen (a folded run today, a
/// folded turn once turns fold), found by its fold mark, by a click on it.
async fn open_fold(recorder: &mut Recorder, screen: &mut Screen) -> Result<()> {
    let case = "open folded long";
    for _ in 0..6 {
        if let Some((column, row)) = fold_on_screen(screen.rows()) {
            let shown = screen.rows().to_vec();
            screen.keep("fold-before");
            let began = Instant::now();
            screen.click(column, row);
            let drawn = screen
                .until("the folded rows", Duration::from_secs(10), |s| {
                    s.rows() != shown
                })
                .await?;
            screen.keep("fold-after");
            recorder.add(case, "time to rows drawn", ms(drawn - began), "ms");
            recorder.add(
                case,
                "longest main-thread stretch",
                ms(screen.stretch_since(began)),
                "ms",
            );
            return Ok(());
        }
        let shown = screen.rows().to_vec();
        screen.press(KeyCode::PageUp, KeyModifiers::NONE);
        let _ = screen
            .until("the page to move", Duration::from_secs(10), |s| {
                s.rows() != shown
            })
            .await;
    }
    recorder.note("open folded: no fold mark (▸ or ›) within six pages of the newest turn");
    Ok(())
}

/// The lowest line of the feed that folds something: one starting with a
/// fold mark, or a turn's line ending in one.
fn fold_on_screen(rows: &[String]) -> Option<(u16, u16)> {
    // The composer and footer take the screen's last lines; a fold is above.
    let feed = rows.len().saturating_sub(8).min(usize::from(HEIGHT));
    rows[..feed].iter().enumerate().rev().find_map(|(y, row)| {
        let trimmed = row.trim_end();
        let at = trimmed
            .char_indices()
            .find(|(_, c)| *c == '▸')
            .map(|(at, _)| at)
            .or_else(|| {
                trimmed
                    .ends_with('›')
                    .then(|| trimmed.len() - '›'.len_utf8())
            })?;
        let column = trimmed[..at].chars().count();
        Some((column as u16, y as u16))
    })
}

/// Case 3: the streaming turn into the long chat while the reader follows
/// its newest row.
async fn stream_into(
    recorder: &mut Recorder,
    screen: &mut Screen,
    served: &mut Served,
    stream: &Chat,
) -> Result<()> {
    let case = "stream into long";
    let turn = &stream.turns[0];
    let pid = std::process::id();
    let memory = || os::system::process_memory(pid).map(|sample| sample.bytes);
    let before = memory()?;
    let written = screen.written();
    let began = Instant::now();
    served.call(Control::Send {
        agent: "long".to_owned(),
        text: turn.prompt.clone(),
    })?;
    let ended = screen
        .until(
            "the stream's end",
            Duration::from_secs(test_chats::STREAM_SECONDS as u64 * 4),
            |s| s.shows(&turn.mark),
        )
        .await?;
    screen.keep("stream-end");
    let after = memory()?;
    let elapsed = (ended - began).as_secs_f64();
    let passes: Vec<_> = screen.passes_since(began).copied().collect();
    let busy: f64 = passes.iter().map(|pass| ms(pass.busy)).sum();
    recorder.add(case, "main-thread busy", busy / elapsed, "ms/s");
    recorder.add(
        case,
        "frames over budget",
        passes
            .iter()
            .filter(|pass| pass.busy > FRAME_BUDGET)
            .count() as f64,
        "count",
    );
    recorder.add(case, "frames drawn", passes.len() as f64, "count");
    recorder.add(
        case,
        "longest main-thread stretch",
        ms(screen.stretch_since(began)),
        "ms",
    );
    recorder.add(
        case,
        "memory growth",
        (after as f64 - before as f64) / (1024.0 * 1024.0),
        "MiB",
    );
    recorder.add(
        case,
        "memory footprint",
        after as f64 / (1024.0 * 1024.0),
        "MiB",
    );
    recorder.add(
        case,
        "terminal bytes written",
        (screen.written() - written) as f64 / elapsed,
        "bytes/s",
    );
    recorder.add(case, "stream duration", elapsed, "s");
    Ok(())
}

/// Five seconds with the long chat open at rest: counts stray ticks, redraws,
/// and main-thread busy time when nothing is arriving.
async fn idle_open(recorder: &mut Recorder, screen: &mut Screen) {
    let case = "idle open long";
    let written = screen.written();
    let began = Instant::now();
    screen.run_for(Duration::from_secs(5)).await;
    let elapsed = began.elapsed().as_secs_f64().max(0.001);
    let passes: Vec<_> = screen.passes_since(began).copied().collect();
    let busy: f64 = passes.iter().map(|pass| ms(pass.busy)).sum();
    recorder.add(case, "main-thread busy", busy / elapsed, "ms/s");
    recorder.add(case, "frames drawn", passes.len() as f64, "count");
    recorder.add(
        case,
        "frames over budget",
        passes
            .iter()
            .filter(|pass| pass.busy > FRAME_BUDGET)
            .count() as f64,
        "count",
    );
    recorder.add(
        case,
        "terminal bytes written",
        (screen.written() - written) as f64 / elapsed,
        "bytes/s",
    );
}

/// The mark of a chat's newest turn: what its drawn tail shows.
pub fn last_mark(chat: &Chat) -> String {
    chat.turns
        .last()
        .map(|turn| turn.mark.clone())
        .unwrap_or_default()
}
