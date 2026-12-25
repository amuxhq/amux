//! How much a link may have in flight: Copa, congestion control that
//! watches the queue its own packets build and keeps it short.
//!
//! A chat and an upload share a link. Control that waits for packets to be
//! lost, as Cubic does, fills whatever buffer the slowest hop has before it
//! slows, and a home router holds a second or more of an uplink: every
//! keystroke then waits behind the upload. It also takes a packet lost to a
//! poor radio for a full buffer, and crawls. Copa (Arun and Balakrishnan,
//! NSDI 2018) reads the queue from the round trip instead: the shortest
//! seen lately is the path's own, and what the present one adds is queue.
//! It sends at the rate that keeps a few packets waiting, so the hop is
//! kept busy and little waits.
//!
//! What is added to the paper's rules:
//!
//! - A queue shorter than [`TOLERANCE`] counts as none. On a fast network
//!   the round trip is less than the time a busy machine takes to wake, and
//!   that would otherwise read as a queue.
//! - Loss slows it only when a round loses more than [`LOSS_TOLERATED`]: a
//!   hop with next to no buffer drops packets without ever delaying them.
//! - A link that moves to another path starts afresh ([`Moves`]). The old
//!   path's round trip says nothing of the new one's: after a move from a
//!   direct path to the relay's, the longer trip would read as queue.
//!
//! Another sender that fills the buffer, as most of the internet's do,
//! would push Copa off the hop. When the queue is never seen short, someone
//! else is filling it, and Copa does as they do until the queue is its own
//! again. Which it is, it finds out by holding back for a round trip: a queue
//! that does not shrink by what it held back is someone else's.

use std::any::Any;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use quinn::congestion::{Controller, ControllerFactory};

/// The queue Copa keeps while no one else fills the path's, in packets:
/// enough that acknowledgements arriving in clumps leave the hop with
/// something to send, and on a slow path no more than [`QUEUE_TIME`] of it.
const QUEUE_PACKETS: f64 = 16.0;
const LEAST_QUEUE_PACKETS: f64 = 4.0;
const QUEUE_TIME: Duration = Duration::from_millis(10);
/// Delay that is not taken for a queue.
const TOLERANCE: Duration = Duration::from_millis(4);
/// The share of a round's packets whose loss is put down to the path.
const LOSS_TOLERATED: f64 = 0.03;
/// The most the window grows in a round trip once it has met a queue, as a
/// share of itself. What it adds shows in the round trip only one later.
const MOST_GROWTH: f64 = 0.125;
/// How far below what the path is delivering the window goes to empty the
/// queue, as a share of it.
const DRAINED: f64 = 0.95;
/// How long the most it delivered in a round trip stands for what the path
/// can: twice this at the longest.
const PEAK_KEPT: Duration = Duration::from_millis(500);
/// How long the shortest round trip seen stands for the path's own.
const BASE_KEPT: Duration = Duration::from_secs(60);
/// The longest queue that links all keeping theirs short leave between them.
const SHORT_QUEUE: Duration = Duration::from_millis(30);
/// How long the queue may go without being seen empty before the window
/// dips for a round trip to let it, and by how much. A link that came when
/// others had one took it for the path's round trip, and would keep more
/// than its share.
const DIP_EVERY: Duration = Duration::from_secs(4);
const DIP: f64 = 0.5;
/// The share of its own part of the queue that must go in a dip for the
/// rest to be its own too.
const ALONE: f64 = 0.6;
/// Round trips a queue of its own is no longer than that after it slows.
const SHORT_WITHIN: u32 = 4;
/// The least a queue brings the window down to, in packets: a chat still
/// gets through while the queue is someone else's.
const LEAST_PACKETS: f64 = 16.0;
/// The most it lets be in flight while someone else fills the queue: more
/// would only have the chat wait longer behind both.
const MOST_BESIDE_RIVAL: f64 = 1_250_000.0;
/// The least loss brings it down to, and what it starts again from when
/// nothing gets through.
const LEAST_AFTER_LOSS_PACKETS: f64 = 4.0;

/// How often a link's packets have moved to another path: counted by the
/// socket that moves them, read by the link's [`Copa`].
#[derive(Clone, Debug, Default)]
pub struct Moves(Arc<AtomicU64>);

/// A [`Moves`] that does not outlive its link.
#[derive(Clone, Debug)]
pub struct WeakMoves(Weak<AtomicU64>);

impl Moves {
    /// The count `connection`'s controller reads.
    pub fn of(connection: &quinn::Connection) -> Option<Self> {
        let control = connection.congestion_state().into_any();
        Some(control.downcast::<Copa>().ok()?.moves)
    }

    pub fn downgrade(&self) -> WeakMoves {
        WeakMoves(Arc::downgrade(&self.0))
    }

    pub(super) fn count(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl WeakMoves {
    pub fn moved(&self) {
        if let Some(count) = self.0.upgrade() {
            count.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn is_gone(&self) -> bool {
        self.0.strong_count() == 0
    }
}

/// The least of what was sampled within a window of time.
#[derive(Clone, Debug, Default)]
struct Least(VecDeque<(Instant, Duration)>);

impl Least {
    fn sample(&mut self, now: Instant, value: Duration, kept: Duration) {
        while self.0.back().is_some_and(|&(_, last)| last >= value) {
            self.0.pop_back();
        }
        self.0.push_back((now, value));
        // The newest stays however old: it is all there is to go by.
        while self.0.len() > 1
            && self
                .0
                .front()
                .is_some_and(|&(at, _)| now.saturating_duration_since(at) > kept)
        {
            self.0.pop_front();
        }
    }

    fn get(&self) -> Option<Duration> {
        self.0.front().map(|&(_, value)| value)
    }
}

/// The most the path delivered in a round trip lately, in bytes a second.
/// Cutting the window leaves that as it was where there is a queue, and
/// lowers it where the round trip only swings, as a radio's does: going by
/// the last round's, each cut would call for the next.
#[derive(Clone, Copy, Debug)]
struct Peak {
    since: Instant,
    now: f64,
    before: f64,
}

impl Peak {
    fn new(since: Instant) -> Self {
        Self {
            since,
            now: 0.0,
            before: 0.0,
        }
    }

    fn sample(&mut self, now: Instant, rate: f64, smoothed: Duration) {
        if now.saturating_duration_since(self.since) > PEAK_KEPT.max(smoothed * 8) {
            *self = Self {
                since: now,
                now: 0.0,
                before: self.now,
            };
        }
        self.now = self.now.max(rate);
    }

    fn get(&self) -> f64 {
        self.now.max(self.before)
    }
}

/// One round trip's packets.
#[derive(Clone, Copy, Debug)]
struct Round {
    began: Instant,
    window: f64,
    acked: u64,
    lost: u64,
    /// The most in flight, as the acknowledgements found it.
    in_flight: u64,
    after_dip: bool,
    /// The link used its window.
    full: bool,
}

impl Round {
    fn new(began: Instant, window: f64) -> Self {
        Self {
            began,
            window,
            acked: 0,
            lost: 0,
            in_flight: 0,
            after_dip: false,
            full: false,
        }
    }
}

/// The window held down for a round trip, to see the queue without its own
/// packets in it.
#[derive(Clone, Copy, Debug)]
struct Dip {
    until: Instant,
    window: f64,
    /// The queue before, and how much of it should go if it is all its own.
    queued: Duration,
    own: Duration,
    /// The shortest round trip since, and those in its second half, when
    /// what was sent before it is gone: their sum and how many.
    least: Duration,
    later: Instant,
    trips: (Duration, u32),
    /// The most the path delivered in a round trip, before or since.
    most_rate: f64,
}

/// Cubic's window (RFC 9438), which most of the internet's senders use: what
/// Copa keeps while one of them fills the queue, to hold its own.
#[derive(Clone, Copy, Debug)]
struct Cubic {
    /// The window at the last loss, in packets, and when that was; none
    /// before the first, while the window doubles.
    lost_at: Option<(f64, Instant)>,
}

impl Cubic {
    /// What is left of the window after a loss.
    const CUT: f64 = 0.7;
    const SCALE: f64 = 0.4;

    /// The window in packets once `share` of a round trip's have arrived.
    fn grown(&self, now: Instant, window: f64, share: f64, trip: Duration) -> f64 {
        let Some((most, since)) = self.lost_at else {
            return window * (1.0 + share);
        };
        let from = most * Self::CUT;
        let back = ((most - from) / Self::SCALE).cbrt();
        let after = (now.saturating_duration_since(since) + trip).as_secs_f64();
        let cubic = Self::SCALE * (after - back).powi(3) + most;
        // On a short round trip, what a sender adding packet by packet gets.
        let steady = from + 0.53 * after / trip.as_secs_f64().max(1e-6);
        let target = cubic.max(steady).min(window * 1.5);
        window + ((target - window) * share).max(0.0)
    }
}

#[derive(Clone, Debug)]
pub struct Copa {
    packet: f64,
    initial_window: u64,
    window: f64,
    /// The window doubles each round trip until a queue is seen.
    starting: bool,
    /// The shortest round trip seen, which the path's own is not under, and
    /// what it was in the last dip, the swings a radio gives it included.
    base: Least,
    path: Duration,
    /// The present one, without the noise of single packets.
    standing: Least,
    smoothed: Option<Duration>,
    /// How much faster than at first the window rises.
    rise: f64,
    round: Round,
    /// The most in flight during the last round, and what it delivered, in
    /// bytes a second.
    last_in_flight: u64,
    rate: f64,
    peak: Peak,
    /// Set while a sender that fills the buffer is on the path.
    rival: Option<Cubic>,
    dip: Option<Dip>,
    /// Round trips in a row that found a long queue, and the window before
    /// them.
    long: u32,
    before: f64,
    /// When the last dip ended.
    dipped: Instant,
    /// What the acknowledgements being processed say: bytes, and the round
    /// trip of the last sent.
    batch: (u64, Option<Duration>),
    moves: Moves,
    moves_seen: u64,
    /// When this path was taken: what was sent before says nothing of it.
    since: Instant,
}

impl Copa {
    fn new(now: Instant, packet: u16, initial_window: u64, moves: Moves) -> Self {
        Self {
            packet: f64::from(packet),
            initial_window,
            window: initial_window as f64,
            starting: true,
            base: Least::default(),
            path: Duration::ZERO,
            standing: Least::default(),
            smoothed: None,
            rise: 1.0,
            round: Round::new(now, initial_window as f64),
            last_in_flight: 0,
            rate: 0.0,
            peak: Peak::new(now),
            rival: None,
            dip: None,
            long: 0,
            before: initial_window as f64,
            dipped: now,
            batch: (0, None),
            moves_seen: moves.count(),
            since: now,
            moves,
        }
    }

    fn least_window(&self) -> f64 {
        LEAST_PACKETS * self.packet
    }

    fn least_after_loss(&self) -> f64 {
        LEAST_AFTER_LOSS_PACKETS * self.packet
    }

    /// One packet of a batch arrived.
    fn acked(&mut self, now: Instant, sent: Instant, bytes: u64) {
        if self.moves_seen != self.moves.count() {
            self.start_on_new_path(now);
        }
        if sent < self.since {
            return;
        }
        let trip = now.saturating_duration_since(sent);
        self.batch.0 += bytes;
        self.batch.1 = Some(self.batch.1.map_or(trip, |least| least.min(trip)));
    }

    /// The batch is done, with `in_flight` bytes still to be acknowledged.
    fn batch_ended(&mut self, now: Instant, in_flight: u64, idle: bool) {
        let (bytes, Some(trip)) = std::mem::take(&mut self.batch) else {
            return;
        };
        let smoothed = self
            .smoothed
            .map_or(trip, |smoothed| (smoothed * 7 + trip) / 8);
        self.smoothed = Some(smoothed);
        self.base.sample(now, trip, BASE_KEPT);
        self.standing.sample(now, trip, smoothed / 2);
        self.round.acked += bytes;
        self.round.in_flight = self.round.in_flight.max(in_flight + bytes);

        let base = self.path(trip);
        let standing = self.standing.get().unwrap_or(trip);
        if let Some(dip) = &mut self.dip {
            dip.least = dip.least.min(trip);
            if now >= dip.later && now < dip.until {
                dip.trips.0 += trip;
                dip.trips.1 += 1;
            }
            let took = now.saturating_duration_since(self.round.began);
            if took >= base {
                dip.most_rate = dip
                    .most_rate
                    .max(self.round.acked as f64 / took.as_secs_f64());
                self.round = Round::new(now, self.window);
            }
            if now >= dip.until {
                self.dip_ended(now, base);
            }
            return;
        }

        // A window the link has no use for says nothing of the path, nor
        // does the rate of what little it sends.
        let most = self.round.in_flight.max(self.last_in_flight);
        let full = !idle && most as f64 * 2.0 >= self.window;
        self.round.full |= full;
        if full && self.steer(now, smoothed, base, standing, bytes) {
            return;
        }
        if now.saturating_duration_since(self.round.began) >= smoothed {
            self.round_ended(now, smoothed);
        }
    }

    /// Moves the window for `bytes` that arrived; true when it began a dip.
    fn steer(
        &mut self,
        now: Instant,
        smoothed: Duration,
        base: Duration,
        standing: Duration,
        bytes: u64,
    ) -> bool {
        // This much of a round trip's packets. One acknowledgement can cover
        // more than the window, which has shrunk since they were sent.
        let share = (bytes as f64 / self.window).min(1.0);
        if let Some(cubic) = self.rival {
            let window = self.window / self.packet;
            let grown = cubic.grown(now, window, share, smoothed) * self.packet;
            self.window = grown.min(MOST_BESIDE_RIVAL.max(self.window));
            return false;
        }
        let queued = standing.saturating_sub(base);
        let over = queued.saturating_sub(TOLERANCE).as_secs_f64();
        // The rate that would leave `keep` waiting, against the present one.
        let keep = self.short_queue() * self.packet;
        if over == 0.0 || self.window * over <= keep * standing.as_secs_f64() {
            self.window += if self.starting {
                bytes as f64
            } else {
                let step = (self.rise * keep).min(self.window * MOST_GROWTH);
                step.max(self.packet) * share
            };
        } else if self.starting {
            // The doubling overshot, by as much again as the path holds. That
            // takes the whole dip to go, so it says nothing of the path.
            self.starting = false;
            self.dip(now, smoothed * 3, base, queued);
            if let Some(dip) = &mut self.dip {
                dip.later = dip.until;
            }
            return true;
        } else {
            // All the way within a round trip or so.
            let least = self.drained(base).max(self.least_window());
            self.window -= (self.window - least).max(0.0) * share;
            self.rise = 1.0;
        }
        false
    }

    fn round_ended(&mut self, now: Instant, smoothed: Duration) {
        let round = std::mem::replace(&mut self.round, Round::new(now, self.window));
        self.last_in_flight = round.in_flight;
        if !round.full {
            return;
        }
        let took = now.saturating_duration_since(round.began).as_secs_f64();
        let rate = round.acked as f64 / took.max(1e-6);
        // The first round after a dip hears of what was sent in it.
        self.rate = if round.after_dip {
            self.rate.max(rate)
        } else {
            rate
        };
        self.peak.sample(now, self.rate, smoothed);
        if self.rival.is_none() && self.lost_too_much(&round) {
            self.starting = false;
            let base = self.path(smoothed);
            let delivered = self.rate * base.as_secs_f64();
            let kept = delivered.min(self.window) * DRAINED;
            self.window = kept.max(self.least_after_loss());
            self.rise = 1.0;
        }
        // Rising since the round began, it may be far from where it should
        // be, and rises faster.
        if self.window > round.window {
            self.rise *= 1.5;
        }
        let base = self.path(smoothed);
        let queued = self.standing.get().unwrap_or(smoothed).saturating_sub(base);
        if queued > SHORT_QUEUE {
            self.long += 1;
        } else {
            self.long = 0;
            self.before = self.window;
        }
        if let Some(cubic) = &mut self.rival
            && round.lost > 0
        {
            cubic.lost_at = Some((round.window.max(self.window) / self.packet, now));
            self.window = (self.window * Cubic::CUT).max(self.least_after_loss());
        }
        // What it does shortens its own queue within a few round trips.
        let stuck = self.rival.is_none() && self.long == SHORT_WITHIN;
        let due = now.saturating_duration_since(self.dipped) >= DIP_EVERY.max(smoothed * 16);
        if self.starting || !(stuck || due) {
            return;
        }
        self.dip(now, smoothed * 2, base, queued);
    }

    fn dip(&mut self, now: Instant, lasts: Duration, base: Duration, queued: Duration) {
        let held = if self.rival.is_some() {
            self.window
        } else {
            self.peak.get() * base.as_secs_f64()
        };
        let window = (held * DIP).max(self.least_window()).min(self.window);
        let own = Duration::from_secs_f64((self.window - window) / self.peak.get().max(1.0));
        self.round = Round::new(now, self.window);
        self.dip = Some(Dip {
            until: now + lasts,
            window,
            queued,
            own: own.min(queued),
            least: Duration::MAX,
            later: now + lasts / 2,
            trips: (Duration::ZERO, 0),
            most_rate: self.rate,
        });
    }

    fn dip_ended(&mut self, now: Instant, base: Duration) {
        let Some(dip) = self.dip.take() else { return };
        let left = dip.least.saturating_sub(base);
        let fell = dip.queued.saturating_sub(left);
        // Alone, the queue is its own packets: half of them are more than
        // is left once they are held back, and leaving they shorten it.
        let rival = left > SHORT_QUEUE && (dip.own < left || fell < dip.own.mul_f64(ALONE));
        if !rival {
            self.rival = None;
            // What the path holds without a queue, and how long it takes.
            if dip.trips.1 > 0 {
                self.path = dip.trips.0 / dip.trips.1;
            }
            let base = self.path(base);
            self.rate = dip.most_rate;
            self.peak = Peak {
                now: self.rate,
                ..Peak::new(now)
            };
            let holds = (self.rate * base.as_secs_f64()).max(self.least_window());
            self.window = self.window.min(holds);
        } else if self.rival.is_none() {
            self.window = self.window.max(self.before.min(MOST_BESIDE_RIVAL));
            self.rival = Some(Cubic { lost_at: None });
        }
        self.long = 0;
        self.dipped = now;
        self.rise = 1.0;
        self.round = Round {
            after_dip: true,
            ..Round::new(now, self.window)
        };
    }

    /// The round trip without a queue, as well as is known: `trip` when
    /// nothing is.
    fn path(&self, trip: Duration) -> Duration {
        self.base.get().unwrap_or(trip).max(self.path)
    }

    /// A window that lets the queue empty: under what the path delivers in
    /// its own round trip.
    fn drained(&self, base: Duration) -> f64 {
        self.peak.get() * base.as_secs_f64() * DRAINED
    }

    /// What may be in flight now.
    fn allowed(&self) -> f64 {
        self.dip
            .map_or(self.window, |dip| dip.window)
            .max(self.least_after_loss())
    }

    /// The queue to keep while no one else fills it, in packets.
    fn short_queue(&self) -> f64 {
        (self.rate * QUEUE_TIME.as_secs_f64() / self.packet)
            .clamp(LEAST_QUEUE_PACKETS, QUEUE_PACKETS)
    }

    fn lost_too_much(&self, round: &Round) -> bool {
        let sent = (round.acked + round.lost) as f64;
        // Two packets of a handful are no share to go by.
        round.lost as f64 > (sent * LOSS_TOLERATED).max(2.0 * self.packet)
    }

    fn lost(&mut self, now: Instant, bytes: u64, persistent: bool) {
        self.round.lost += bytes;
        if persistent {
            // Nothing got through for several round trips.
            self.window = self.least_after_loss();
            self.starting = true;
            self.rival = None;
            self.dip = None;
            self.rise = 1.0;
            self.round = Round::new(now, self.window);
        }
    }

    /// Forgets the path the link left. The window is kept up to what a new
    /// link starts with, and doubles from there.
    fn start_on_new_path(&mut self, now: Instant) {
        let window = (self.window as u64).min(self.initial_window);
        *self = Self {
            window: window as f64,
            ..Self::new(
                now,
                self.packet as u16,
                self.initial_window,
                self.moves.clone(),
            )
        };
    }
}

impl Controller for Copa {
    fn on_ack(
        &mut self,
        now: Instant,
        sent: Instant,
        bytes: u64,
        _app_limited: bool,
        _rtt: &quinn_proto::RttEstimator,
    ) {
        self.acked(now, sent, bytes);
    }

    fn on_end_acks(
        &mut self,
        now: Instant,
        in_flight: u64,
        app_limited: bool,
        _largest_packet_num_acked: Option<u64>,
    ) {
        self.batch_ended(now, in_flight, app_limited);
    }

    fn on_congestion_event(
        &mut self,
        now: Instant,
        _sent: Instant,
        is_persistent_congestion: bool,
        lost_bytes: u64,
    ) {
        self.lost(now, lost_bytes, is_persistent_congestion);
    }

    fn on_mtu_update(&mut self, new_mtu: u16) {
        self.packet = f64::from(new_mtu);
    }

    fn window(&self) -> u64 {
        self.allowed() as u64
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        self.initial_window
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

/// Makes each connection its own [`Copa`].
#[derive(Clone, Copy, Debug)]
pub struct CopaConfig {
    pub initial_window: u64,
}

impl ControllerFactory for CopaConfig {
    fn build(self: Arc<Self>, now: Instant, current_mtu: u16) -> Box<dyn Controller> {
        Box::new(Copa::new(
            now,
            current_mtu,
            self.initial_window,
            Moves::default(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Reverse;
    use std::collections::{BTreeMap, BinaryHeap};

    use super::*;

    const PACKET: u64 = 1_200;

    /// What decides a modelled sender's window.
    enum Control {
        Copa(Box<Copa>),
        /// Fills the buffer until it loses packets, as most of what shares
        /// a home's line does.
        Cubic {
            window: f64,
            cubic: Cubic,
            recovered: u64,
        },
    }

    struct Sender {
        control: Control,
        /// The packets on their way, by number, with when they were sent.
        flying: BTreeMap<u64, Instant>,
        next: u64,
        /// When the pacer lets the next packet go.
        next_send: Instant,
        smoothed: Duration,
        delivered: u64,
        lost: u64,
    }

    /// One hop that every sender's packets cross, with a queue in front.
    struct Hop {
        bytes_per_s: f64,
        round_trip: Duration,
        buffer: Duration,
        lost_per_mille: u64,
        /// The most a radio adds to the round trip, another every 10 ms.
        swing: Duration,
    }

    struct Line {
        hop: Hop,
        began: Instant,
        now: Instant,
        free: Instant,
        last_back: Instant,
        senders: Vec<Sender>,
        arrivals: BinaryHeap<Reverse<(Instant, usize, u64)>>,
        random: u64,
        /// How long each packet waited in the queue.
        waits: Vec<Duration>,
    }

    impl Line {
        fn new(mbit: f64, round_trip_ms: u64, buffer_ms: u64) -> Self {
            let now = Instant::now();
            Self {
                hop: Hop {
                    bytes_per_s: mbit * 1e6 / 8.0,
                    round_trip: Duration::from_millis(round_trip_ms),
                    buffer: Duration::from_millis(buffer_ms),
                    lost_per_mille: 0,
                    swing: Duration::ZERO,
                },
                began: now,
                now,
                free: now,
                last_back: now,
                senders: Vec::new(),
                arrivals: BinaryHeap::new(),
                random: 0x9e37_79b9_7f4a_7c15,
                waits: Vec::new(),
            }
        }

        fn losing(mut self, per_mille: u64) -> Self {
            self.hop.lost_per_mille = per_mille;
            self
        }

        fn add(&mut self, control: Control) {
            self.senders.push(Sender {
                control,
                flying: BTreeMap::new(),
                next: 0,
                next_send: self.now,
                smoothed: self.hop.round_trip,
                delivered: 0,
                lost: 0,
            });
        }

        fn add_copa(&mut self) -> Moves {
            let moves = Moves::default();
            let copa = Copa::new(self.now, PACKET as u16, 32 * PACKET, moves.clone());
            self.add(Control::Copa(Box::new(copa)));
            moves
        }

        fn add_cubic(&mut self) {
            self.add(Control::Cubic {
                window: 10.0,
                cubic: Cubic { lost_at: None },
                recovered: 0,
            });
        }

        fn chance(&mut self, per_mille: u64) -> bool {
            self.random ^= self.random << 13;
            self.random ^= self.random >> 7;
            self.random ^= self.random << 17;
            self.random % 1_000 < per_mille
        }

        /// Runs for `seconds`, and says what each sender got through in
        /// megabits a second.
        fn run(&mut self, seconds: f64) -> Vec<f64> {
            let until = self.now + Duration::from_secs_f64(seconds);
            let before: Vec<u64> = self.senders.iter().map(|s| s.delivered).collect();
            self.waits.clear();
            while self.now < until {
                for index in 0..self.senders.len() {
                    self.give_up(index);
                    self.send(index);
                }
                while self
                    .arrivals
                    .peek()
                    .is_some_and(|Reverse((at, ..))| *at <= self.now)
                {
                    let Reverse((_, index, number)) = self.arrivals.pop().expect("peeked");
                    self.acknowledge(index, number);
                }
                self.now += Duration::from_micros(250);
            }
            self.senders
                .iter()
                .zip(before)
                .map(|(sender, before)| (sender.delivered - before) as f64 * 8.0 / 1e6 / seconds)
                .collect()
        }

        /// Takes everything for lost when nothing has come back for long.
        fn give_up(&mut self, index: usize) {
            let now = self.now;
            let sender = &mut self.senders[index];
            let last = sender.flying.last_key_value().map(|(_, &sent)| sent);
            if last
                .is_some_and(|sent| now - sent > (sender.smoothed * 3).max(Duration::from_secs(1)))
            {
                sender.flying.clear();
                match &mut sender.control {
                    Control::Copa(copa) => copa.lost(now, 0, true),
                    Control::Cubic { window, .. } => *window = 4.0,
                }
            }
        }

        fn send(&mut self, index: usize) {
            loop {
                let sender = &mut self.senders[index];
                let window = match &sender.control {
                    Control::Copa(copa) => copa.allowed(),
                    Control::Cubic { window, .. } => *window * PACKET as f64,
                };
                let in_flight = sender.flying.len() as u64 * PACKET;
                if (in_flight + PACKET) as f64 > window || sender.next_send > self.now {
                    return;
                }
                let gap = sender.smoothed.as_secs_f64() * PACKET as f64 / (window * 1.25);
                let earliest = self.now.checked_sub(Duration::from_millis(1));
                sender.next_send = sender.next_send.max(earliest.unwrap_or(self.now))
                    + Duration::from_secs_f64(gap);
                let number = sender.next;
                sender.next += 1;
                sender.flying.insert(number, self.now);
                let starts = self.free.max(self.now);
                let wait = starts - self.now;
                if wait > self.hop.buffer {
                    continue;
                }
                self.waits.push(wait);
                self.free = starts + Duration::from_secs_f64(PACKET as f64 / self.hop.bytes_per_s);
                if !self.chance(self.hop.lost_per_mille) {
                    // A radio's turn comes sooner or later, and holds up
                    // everything behind it.
                    let turn = (self.free - self.began).as_millis() as u64 / 10;
                    let drawn = turn.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 54;
                    let held = self.hop.swing.mul_f64(drawn as f64 / 1_023.0);
                    let back = (self.free + self.hop.round_trip + held).max(self.last_back);
                    self.last_back = back;
                    self.arrivals.push(Reverse((back, index, number)));
                }
            }
        }

        fn acknowledge(&mut self, index: usize, number: u64) {
            let now = self.now;
            let sender = &mut self.senders[index];
            let Some(sent) = sender.flying.remove(&number) else {
                return;
            };
            sender.delivered += PACKET;
            sender.smoothed = (sender.smoothed * 7 + (now - sent)) / 8;
            let lost: Vec<u64> = sender
                .flying
                .range(..number.saturating_sub(2))
                .map(|(&number, _)| number)
                .collect();
            for lost in &lost {
                sender.flying.remove(lost);
            }
            sender.lost += lost.len() as u64 * PACKET;
            let in_flight = sender.flying.len() as u64 * PACKET;
            match &mut sender.control {
                Control::Copa(copa) => {
                    copa.acked(now, sent, PACKET);
                    copa.batch_ended(now, in_flight, false);
                    if !lost.is_empty() {
                        copa.lost(now, lost.len() as u64 * PACKET, false);
                    }
                }
                Control::Cubic {
                    window,
                    cubic,
                    recovered,
                } => {
                    *window = cubic.grown(now, *window, 1.0 / *window, sender.smoothed);
                    if lost.last().is_some_and(|last| last >= recovered) {
                        cubic.lost_at = Some((*window, now));
                        *window *= Cubic::CUT;
                        *recovered = sender.next;
                    }
                }
            }
        }

        /// The wait 95 in a hundred packets were under.
        fn wait_ms(&self) -> f64 {
            let mut waits = self.waits.clone();
            waits.sort();
            waits[waits.len() * 95 / 100].as_secs_f64() * 1e3
        }
    }

    /// What a home's uplink, a good line and a far one are like: megabits a
    /// second, and the round trip in milliseconds.
    const LINES: [(f64, u64); 4] = [(5.0, 100), (20.0, 60), (100.0, 60), (100.0, 200)];

    #[test]
    fn fills_a_line_and_keeps_its_queue_short() {
        for (mbit, trip) in LINES {
            let mut line = Line::new(mbit, trip, 1_000);
            line.add_copa();
            line.run(4.0);
            let got = line.run(6.0)[0];
            let wait = line.wait_ms();
            assert!(
                got > 0.85 * mbit && wait < 40.0,
                "{mbit} Mbit/s, {trip} ms: {got:.1} through, {wait:.0} ms waiting"
            );
        }
    }

    #[test]
    fn one_acknowledgement_for_many_windows_does_not_silence_it() {
        let start = Instant::now();
        let ms = |ms| start + Duration::from_millis(ms);
        let mut copa = Copa::new(start, PACKET as u16, 32 * PACKET, Moves::default());
        // A short trip, then ever longer ones, each for far more than the
        // window: the machine woke late.
        for at in 1..200 {
            copa.acked(ms(at * 40), ms(at * 40 - at.min(35)), 400 * PACKET);
            copa.batch_ended(ms(at * 40), 0, false);
            assert!(copa.window >= copa.least_window(), "{copa:?}");
        }
    }

    #[test]
    fn packets_lost_to_the_path_do_not_slow_it() {
        for (mbit, trip) in LINES {
            let mut line = Line::new(mbit, trip, 1_000).losing(10);
            line.add_copa();
            line.run(4.0);
            let got = line.run(6.0)[0];
            assert!(got > 0.8 * mbit, "{mbit} Mbit/s, {trip} ms: {got:.1}");
        }
    }

    #[test]
    fn a_hop_with_little_buffer_loses_few_packets() {
        for (mbit, trip) in LINES {
            let mut line = Line::new(mbit, trip, 20);
            line.add_copa();
            line.run(4.0);
            let before = line.senders[0].lost;
            let got = line.run(6.0)[0];
            let lost = (line.senders[0].lost - before) as f64 / (got * 6e6 / 8.0);
            assert!(
                got > 0.75 * mbit && lost < 0.05,
                "{mbit} Mbit/s, {trip} ms: {got:.1} through, {lost:.3} lost"
            );
        }
    }

    #[test]
    fn two_links_share_a_line_with_a_short_queue() {
        for (mbit, trip) in LINES {
            let mut line = Line::new(mbit, trip, 1_000);
            line.add_copa();
            line.run(3.0);
            line.add_copa();
            line.run(10.0);
            let got = line.run(20.0);
            let wait = line.wait_ms();
            let less = got[0].min(got[1]) / got[0].max(got[1]);
            assert!(
                less > 0.25 && wait < 60.0,
                "{mbit} Mbit/s, {trip} ms: {got:.1?} through, {wait:.0} ms waiting"
            );
        }
    }

    /// What a sender gets beside one that fills the queue, there before it
    /// or after, and the line once the other is done.
    fn beside_cubic(line: &mut Line, first: bool, add: fn(&mut Line)) -> f64 {
        if first {
            add(line);
            line.run(2.0);
            line.add_cubic();
        } else {
            line.add_cubic();
            line.run(0.5);
            add(line);
        }
        line.run(8.0);
        let (this, other) = if first { (0, 1) } else { (1, 0) };
        let beside = line.run(20.0)[this];
        line.senders[other].next_send += Duration::from_secs(3_600);
        line.run(15.0);
        beside
    }

    #[test]
    fn beside_a_sender_that_fills_the_queue_it_holds_its_own() {
        for (mbit, trip) in [(20.0, 60), (50.0, 100)] {
            for (buffer, first) in [(200, true), (500, false)] {
                let mut line = Line::new(mbit, trip, buffer);
                let cubic = beside_cubic(&mut line, first, Line::add_cubic);
                let mut line = Line::new(mbit, trip, buffer);
                let copa = beside_cubic(&mut line, first, |line| {
                    line.add_copa();
                });
                let after = line.run(6.0).into_iter().sum::<f64>();
                let wait = line.wait_ms();
                assert!(
                    copa > (0.4 * cubic).min(0.1 * mbit) && after > 0.85 * mbit && wait < 40.0,
                    "{mbit} Mbit/s, {trip} ms, {buffer} ms of buffer: {copa:.1} through where \
                     Cubic gets {cubic:.1}, then {after:.1} with {wait:.0} ms waiting"
                );
            }
        }
    }

    #[test]
    fn a_move_to_a_longer_path_is_not_taken_for_a_queue() {
        let mut line = Line::new(300.0, 4, 1_000);
        let moves = line.add_copa();
        line.run(4.0);
        line.hop.round_trip = Duration::from_millis(80);
        line.hop.bytes_per_s = 50e6 / 8.0;
        moves.downgrade().moved();
        line.run(2.0);
        let got = line.run(4.0)[0];
        let wait = line.wait_ms();
        assert!(
            got > 0.85 * 50.0 && wait < 40.0,
            "{got:.1} through, {wait:.0} ms waiting"
        );
    }

    #[test]
    fn a_path_that_grows_longer_or_swings_is_not_taken_for_a_queue() {
        for (mbit, trip) in [(20.0, 60), (100.0, 40), (300.0, 20)] {
            for (longer, swing) in [(20, 0), (0, 10), (0, 40)] {
                let mut line = Line::new(mbit, trip, 1_000);
                line.add_copa();
                line.run(4.0);
                line.hop.round_trip += Duration::from_millis(longer);
                line.hop.swing = Duration::from_millis(swing);
                line.run(6.0);
                let got = line.run(5.0)[0];
                let wait = line.wait_ms();
                assert!(
                    got > 0.85 * mbit && wait < 60.0,
                    "{mbit} Mbit/s, {trip} ms, then {longer} ms longer and swinging by {swing}: \
                     {got:.1} through, {wait:.0} ms waiting"
                );
            }
        }
    }
}
