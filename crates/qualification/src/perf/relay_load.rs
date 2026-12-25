//! Load on a relay in a process of its own, so what the relay costs is
//! read apart from what the hosts driving it cost.
//!
//! One process serves the relay, with a stand-in for the cloud's
//! credentials, and writes where it is to a file; another holds any number
//! of hosts, in pairs, and drives them one of three ways: idle, so what is
//! measured is what a held link costs; paced, every pair sending messages
//! on a schedule, so what is measured is how late they arrive as the load
//! grows; or bulk, every pair sending as fast as its link takes bytes.
//!
//! Some of a paced load's hosts can send in bulk instead, so what is
//! measured is what a few heavy senders cost everyone else. And hosts can
//! dial the relay all within a few seconds, as they do after it restarts:
//! what is measured then is how many link at the first try and how soon.
//!
//! A paced message is timed from when it was due, not from when it was
//! written: a sender held up by a full link would otherwise leave the wait
//! out of the very latencies it caused.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use node::harness::RelayHost;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::relay::{Carrier, Dialled, Relay, link_pairs, percentile};

const MIB: f64 = 1024.0 * 1024.0;

/// Where a relay serves, as its process writes it for the hosts'.
#[derive(Serialize, Deserialize)]
struct Served {
    tcp: SocketAddr,
    udp: SocketAddr,
    certificate: Vec<u8>,
}

/// Serves a relay on `bind` until the process is ended, writing where to
/// `served`.
pub async fn serve(bind: SocketAddr, served: &Path) -> Result<()> {
    let relay = Relay::start(Carrier::QuicOverUdp, bind).await?;
    let (tcp, udp) = relay.dialled.addrs();
    let text = serde_json::to_vec(&Served {
        tcp,
        udp,
        certificate: relay.dialled.certificate.clone(),
    })?;
    // Written whole, then named: the hosts' process waits for the name.
    let writing = served.with_extension("writing");
    std::fs::write(&writing, text)?;
    std::fs::rename(&writing, served)?;
    std::future::pending::<()>().await;
    drop(relay);
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drive {
    Idle,
    /// Each sending host's bytes a second, in messages of `message` bytes.
    Paced {
        rate: u64,
        message: usize,
    },
    Bulk,
}

#[derive(Clone, Debug)]
pub struct Load {
    pub carrier: Carrier,
    /// Hosts linked to the relay; even, since they pair up.
    pub hosts: usize,
    /// How many of them send, from the first.
    pub sending: usize,
    /// How many of those send in bulk as well, on a stream of its own beside
    /// the messages, from the first.
    pub heavy: usize,
    pub drive: Drive,
    pub warm_up: Duration,
    pub window: Duration,
}

/// What the hosts saw.
#[derive(Clone, Debug, Serialize)]
pub struct Seen {
    pub hosts: usize,
    pub link_s: f64,
    pub pair_s: f64,
    pub received_mib_s: f64,
    pub messages: usize,
    /// Messages due in the window that had not arrived when it ended.
    pub missing: u64,
    pub late_p50_ms: f64,
    pub late_p99_ms: f64,
    pub late_max_ms: f64,
    /// The slowest and fastest tenth of the bulk senders' rates, over the
    /// mean: both 1 when the relay is shared evenly.
    pub slow_tenth: f64,
    pub fast_tenth: f64,
    /// What the heavy hosts' partners received in bulk, and how late the
    /// messages on the same links were.
    pub heavy_mib_s: f64,
    pub heavy_late_p50_ms: f64,
    pub heavy_late_p99_ms: f64,
    /// What QUIC measured of the first sender's link to its partner.
    pub first_link: String,
}

/// Links the load's hosts to the relay `served` names and drives them.
/// Says when the measured window starts and ends on standard output, a
/// line each, for whoever measures the relay's process beside it.
pub async fn drive(served: &Path, load: &Load) -> Result<Seen> {
    if load.hosts == 0
        || !load.hosts.is_multiple_of(2)
        || load.sending > load.hosts
        || load.heavy > load.sending
    {
        bail!("hosts come in pairs, and no more send than there are");
    }
    let served = read_served(served)?;
    let relay = Arc::new(Dialled::new(
        load.carrier,
        served.tcp,
        served.udp,
        served.certificate,
    )?);
    let accounts = (0..load.hosts / 2)
        .map(|_| Uuid::new_v4())
        .collect::<Vec<_>>();
    let started = Instant::now();
    let hosts = relay.link_hosts(&accounts).await?;
    let link_s = started.elapsed().as_secs_f64();
    println!("linked {link_s:.2}");
    let started = Instant::now();
    link_pairs(&hosts).await?;
    let pair_s = started.elapsed().as_secs_f64();
    println!("paired {pair_s:.2}");

    let epoch = Instant::now();
    let opens = epoch + load.warm_up;
    let closes = opens + load.window;
    // Each sender's messages, or its bulk where that is all the load is;
    // then the heavy ones' bulk.
    let counts: Arc<Vec<AtomicU64>> = Arc::new(
        (0..load.sending + load.heavy)
            .map(|_| AtomicU64::new(0))
            .collect(),
    );
    let mut reading = JoinSet::new();
    let mut writing = JoinSet::new();
    let each = (0..load.sending)
        .map(|index| (index, index, load.drive))
        .chain((0..load.heavy).map(|index| (index, load.sending + index, Drive::Bulk)));
    for (index, count, drive) in each {
        let (host, partner) = (&hosts[index], &hosts[index ^ 1]);
        if drive == Drive::Idle {
            continue;
        }
        reading.spawn(read(
            partner.clone(),
            epoch,
            (opens, closes),
            counts.clone(),
        ));
        writing.spawn(write(
            host.clone(),
            partner.id(),
            count as u64,
            drive,
            (index as f64) / (load.sending as f64),
            (epoch, closes),
        ));
    }
    tokio::time::sleep_until(opens.into()).await;
    let before = total(&counts);
    let each_before = snapshot(&counts);
    println!("window opens");
    tokio::time::sleep_until(closes.into()).await;
    println!("window closes");
    let first_link = hosts[0].path_stats(hosts[1].id()).unwrap_or_default();
    let received = total(&counts) - before;
    let mut rates: Vec<f64> = snapshot(&counts)
        .iter()
        .zip(&each_before)
        .map(|(after, before)| (after - before) as f64)
        .collect();
    let heavy = rates.split_off(load.sending);
    if let Some(ended) = writing.try_join_next()
        && load.drive == Drive::Bulk
    {
        bail!("a sender ended inside the window: {ended:?}");
    }

    // Messages due inside the window may still be on their way.
    let mut late = Vec::new();
    let mut heavy_late = Vec::new();
    let mut expected = 0;
    if let Drive::Paced { rate, message } = load.drive {
        let per_host = load.window.as_secs_f64() * rate as f64 / message as f64;
        expected = (per_host * load.sending as f64) as u64;
        while let Some(read) = reading.join_next().await {
            let (sender, read) = read?.context("read a paced stream")?;
            if sender < load.heavy {
                heavy_late.extend(read);
            } else {
                late.extend(read);
            }
        }
        late.sort();
        heavy_late.sort();
    }
    writing.abort_all();
    reading.abort_all();
    rates.sort_by(f64::total_cmp);
    let mean = rates.iter().sum::<f64>() / rates.len().max(1) as f64;
    let tenth = (rates.len() / 10).max(1);
    let share = |rates: &[f64]| rates.iter().sum::<f64>() / rates.len().max(1) as f64 / mean;
    Ok(Seen {
        hosts: load.hosts,
        link_s,
        pair_s,
        received_mib_s: received as f64 / MIB / load.window.as_secs_f64(),
        missing: expected.saturating_sub((late.len() + heavy_late.len()) as u64),
        messages: late.len() + heavy_late.len(),
        late_p50_ms: percentile(&late, 0.50),
        late_p99_ms: percentile(&late, 0.99),
        late_max_ms: percentile(&late, 1.0),
        slow_tenth: share(&rates[..tenth.min(rates.len())]),
        fast_tenth: share(&rates[rates.len().saturating_sub(tenth)..]),
        heavy_mib_s: heavy.iter().sum::<f64>() / MIB / load.window.as_secs_f64(),
        heavy_late_p50_ms: percentile(&heavy_late, 0.50),
        heavy_late_p99_ms: percentile(&heavy_late, 0.99),
        first_link,
    })
}

/// What hosts that all dialled within a few seconds saw.
#[derive(Clone, Debug, Serialize)]
pub struct Arrived {
    pub hosts: usize,
    pub linked: usize,
    pub link_p50_ms: f64,
    pub link_p99_ms: f64,
    pub link_max_ms: f64,
    /// The dials that failed, by why.
    pub failed: BTreeMap<String, usize>,
}

/// Dials `hosts` hosts once each, at even spacing over `within`, however
/// many are still linking: what a relay meets when it restarts.
pub async fn arrive(
    served: &Path,
    carrier: Carrier,
    hosts: usize,
    within: Duration,
) -> Result<Arrived> {
    let served = read_served(served)?;
    let relay = Arc::new(Dialled::new(
        carrier,
        served.tcp,
        served.udp,
        served.certificate,
    )?);
    let started = Instant::now();
    let mut dialling = JoinSet::new();
    for index in 0..hosts {
        let relay = relay.clone();
        let due = started + within.mul_f64(index as f64 / hosts as f64);
        dialling.spawn(async move {
            tokio::time::sleep_until(due.into()).await;
            let linked = relay.link_host(Uuid::new_v4()).await;
            (due.elapsed(), linked)
        });
    }
    let mut links = Vec::with_capacity(hosts);
    let mut took = Vec::with_capacity(hosts);
    let mut failed = BTreeMap::new();
    while let Some(dialled) = dialling.join_next().await {
        match dialled? {
            (elapsed, Ok(link)) => {
                took.push(elapsed);
                links.push(link);
            }
            (_, Err(error)) => *failed.entry(format!("{error:#}")).or_default() += 1,
        }
    }
    took.sort();
    Ok(Arrived {
        hosts,
        linked: links.len(),
        link_p50_ms: percentile(&took, 0.50),
        link_p99_ms: percentile(&took, 0.99),
        link_max_ms: percentile(&took, 1.0),
        failed,
    })
}

fn read_served(served: &Path) -> Result<Served> {
    let text = std::fs::read(served).with_context(|| format!("read {}", served.display()))?;
    Ok(serde_json::from_slice(&text)?)
}

fn total(counts: &[AtomicU64]) -> u64 {
    counts
        .iter()
        .map(|count| count.load(Ordering::Relaxed))
        .sum()
}

fn snapshot(counts: &[AtomicU64]) -> Vec<u64> {
    counts
        .iter()
        .map(|count| count.load(Ordering::Relaxed))
        .collect()
}

/// How long after the window a reader waits for the messages due in it.
const STRAGGLERS: Duration = Duration::from_secs(3);

/// Reads one stream a partner opens, and says whose it is: the lateness of
/// each message due inside the window, or for a bulk stream only the bytes.
async fn read(
    host: Arc<RelayHost>,
    epoch: Instant,
    (opens, closes): (Instant, Instant),
    counts: Arc<Vec<AtomicU64>>,
) -> Result<(usize, Vec<Duration>)> {
    let mut stream = host.accept().await.context("no stream came")?;
    let sender = stream.read_u64().await? as usize;
    let message = stream.read_u64().await? as usize;
    let count = counts
        .get(sender)
        .ok_or_else(|| anyhow!("no such sender"))?;
    let mut late = Vec::new();
    let mut buffer = vec![0_u8; if message == 0 { 64 * 1024 } else { message }];
    let reading = async {
        loop {
            if message == 0 {
                let read = stream.read(&mut buffer).await?;
                if read == 0 {
                    return Ok(());
                }
                count.fetch_add(read as u64, Ordering::Relaxed);
                continue;
            }
            stream.read_exact(&mut buffer).await?;
            let now = Instant::now();
            count.fetch_add(message as u64, Ordering::Relaxed);
            let (stamp, _) = buffer
                .split_first_chunk::<8>()
                .expect("a message holds a stamp");
            let due = epoch + Duration::from_nanos(u64::from_be_bytes(*stamp));
            if due >= closes {
                return Ok::<_, anyhow::Error>(());
            }
            if due >= opens {
                late.push(now.saturating_duration_since(due));
            }
        }
    };
    if let Ok(ended) = tokio::time::timeout_at((closes + STRAGGLERS).into(), reading).await {
        ended?;
    }
    Ok((sender, late))
}

/// Opens a stream to `partner` and writes into it as `drive` says. Paced
/// senders start `phase` of an interval apart, so they do not all send at
/// one instant.
async fn write(
    host: Arc<RelayHost>,
    partner: node::HostId,
    index: u64,
    drive: Drive,
    phase: f64,
    (epoch, closes): (Instant, Instant),
) -> Result<()> {
    let mut stream = host.open(partner).await?;
    stream.write_u64(index).await?;
    let message = match drive {
        Drive::Paced { message, .. } => message as u64,
        Drive::Idle | Drive::Bulk => 0,
    };
    stream.write_u64(message).await?;
    match drive {
        Drive::Idle => Ok(()),
        Drive::Bulk => {
            let chunk = vec![0x5a_u8; 64 * 1024];
            loop {
                stream.write_all(&chunk).await?;
            }
        }
        Drive::Paced { rate, message } => {
            let every = Duration::from_secs_f64(message as f64 / rate as f64);
            let mut due = epoch + every.mul_f64(phase);
            let mut buffer = vec![0x5a_u8; message];
            // One past the window tells the reader it has them all.
            while due < closes + every {
                tokio::time::sleep_until(due.into()).await;
                let stamp = due.saturating_duration_since(epoch).as_nanos() as u64;
                buffer[..8].copy_from_slice(&stamp.to_be_bytes());
                stream.write_all(&buffer).await?;
                stream.flush().await?;
                due += every;
            }
            tokio::time::sleep(STRAGGLERS).await;
            Ok(())
        }
    }
}
