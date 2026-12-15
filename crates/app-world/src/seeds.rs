//! Runs of an app that a seed decides: what the person does, what the
//! agents and the devices do, and what goes wrong between them, picked at
//! random and the same each time for the same seed.
//!
//! Nothing is asserted of a run but what always holds: an attached app's
//! core is checked after every step it takes, and at each moment the native
//! side takes what changed (a moment the seed picks too) the screen it
//! built from what it was handed is compared with the core's own.
//!
//! Making two devices and their agents costs as much as a run of a dozen
//! steps, so a block of seeds shares one world: each seed's run starts
//! where the one before ended, with the holds released and the devices
//! linked again. A failure prints its seed and what happened, and
//! `APP_SEED=<seed>` runs that seed again, after the seeds before it in its
//! block.

use std::cell::Cell;
use std::fmt::Debug;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use app_core::asks::AsksView;
use app_core::composer::ComposerView;
use app_core::kit::{App, ChatId, Handed, HostNews, Kind, Ms, Parts};
use app_core::terminals::{TerminalKeyPress, TerminalsAct};
use app_core::{Act, Offer, Screen};
use app_test::TestApp;
use models::rng::Rng;
use ui_state::AgentKey;

use crate::{Ask, Held, Machine, Step, Tool, ToolClass, World};

/// The variable that names the one seed to run.
pub const SEED_ENV: &str = "APP_SEED";
/// How many seeds share a world.
pub const BLOCK: u64 = 25;
/// Of the takes that changed something, those compared with a screen built
/// from nothing. A memo that kept a part it should not have shows it until
/// its key moves, over many takes, so sampling finds it; a seed's last take
/// is compared too.
const CHECK_ONE_TAKE_IN: u64 = 16;

/// How an app is walked: on a phone or not, made how, and what it does
/// that other apps do not.
pub struct Walker<A: App, O> {
    pub phone: bool,
    pub config: A::Config,
    /// What the person does first on each new world, as an app is set up.
    pub start: fn(&mut Walk<A>),
    /// Things that happen in one seed's run.
    pub steps: usize,
    pub own: O,
}

impl<A, F, O> Walker<A, O>
where
    A: App<Screen = Screen<F>> + 'static,
    A::Config: Clone,
    A::Intent: Debug + Clone + From<Act> + 'static,
    F: Parts + Clone + Default + PartialEq + Debug,
    Screen<F>: Handed + Debug,
    O: Fn(&mut Walk<A>) -> Option<A::Intent>,
{
    /// Runs each of `seeds`, which start and end at a block's edge, or
    /// only up to `APP_SEED` in its block when that is one of them.
    ///
    /// # Panics
    ///
    /// When a seed's run fails, saying which, or `APP_SEED` is not a
    /// number.
    pub fn walk(&self, seeds: Range<u64>) {
        assert!(
            seeds.start.is_multiple_of(BLOCK) && seeds.end.is_multiple_of(BLOCK),
            "seeds are walked in blocks of {BLOCK}"
        );
        // Each block by its first seed and the seed after its last.
        let mut blocks: Vec<(u64, u64)> = (seeds.start..seeds.end)
            .step_by(BLOCK as usize)
            .map(|start| (start, start + BLOCK))
            .collect();
        if let Ok(seed) = std::env::var(SEED_ENV) {
            let seed: u64 = seed
                .parse()
                .unwrap_or_else(|_| panic!("{SEED_ENV}={seed:?} is not a number"));
            if !seeds.contains(&seed) {
                return;
            }
            let start = seed / BLOCK * BLOCK;
            blocks = vec![(start, seed + 1)];
        }
        let running = Cell::new(None);
        for (start, end) in blocks {
            // The whole block unwinds together, so that its world is
            // dropped while the failure unwinds and prints its story.
            let walked = catch_unwind(AssertUnwindSafe(|| {
                let mut walk = Walk::new(start, self.phone, self.config.clone());
                (self.start)(&mut walk);
                for seed in start..end {
                    running.set(Some(seed));
                    walk.rng = Rng::new(seed);
                    walk.run(self.steps, &self.own);
                }
            }));
            if let Err(failed) = walked {
                let seed = running.get().expect("a seed was running");
                eprintln!(
                    "seed {seed} failed: {SEED_ENV}={seed} runs it again, after seeds {}..{seed} on the same world",
                    start
                );
                resume_unwind(failed);
            }
        }
    }
}

/// One run: an app on one device, paired with another, both with agents.
pub struct Walk<A: App> {
    pub w: World,
    pub rng: Rng,
    /// The device the app runs on.
    pub here: Machine,
    /// Another, whose agents the app reaches over a link that may be cut.
    pub far: Machine,
    pub app: TestApp<A>,
    config: A::Config,
    /// Whether `here` is a phone, which runs no agents and may be sent to
    /// the background.
    phone: bool,
    held: Vec<Held>,
    cut: bool,
    named: u32,
}

impl<A, F> Walk<A>
where
    A: App<Screen = Screen<F>> + 'static,
    A::Config: Clone,
    A::Intent: Debug + Clone + From<Act> + 'static,
    F: Parts + Clone + Default + PartialEq + Debug,
    Screen<F>: Handed + Debug,
{
    /// Two paired devices with an agent each (a phone has none), and the
    /// app on the first.
    fn new(seed: u64, phone: bool, config: A::Config) -> Self {
        let mut w = World::new(seed);
        let far = w.machine_running("far", &[&crate::experiments::TERMINALS]);
        let here = match phone {
            true => w.phone("phone"),
            false => w.machine_running("here", &[&crate::experiments::TERMINALS]),
        };
        w.pair(here, far);
        far.agent("far-away");
        if !phone {
            here.agent("close-by");
        }
        w.settle();
        let mut app = w.attach_with::<A>(here, config.clone());
        // The native side takes what changed only when the seed says, as
        // a busy main thread does. Its copy is compared with a screen built
        // from nothing on a sample of takes and at the end: every take
        // would build each screen twice.
        app.hold_takes().check_one_take_in(CHECK_ONE_TAKE_IN);
        w.settle();
        Self {
            w,
            rng: Rng::new(seed),
            here,
            far,
            app,
            config,
            phone,
            held: Vec::new(),
            cut: false,
            named: 0,
        }
    }

    /// `steps` things happen, each one picked by the seed: something the
    /// person does (`own` says what is particular to this app), something
    /// an agent or a device does, or something that goes wrong between
    /// them. Then whatever is held goes on and the devices reach each
    /// other again, so no call is left half made.
    fn run(&mut self, steps: usize, own: &impl Fn(&mut Self) -> Option<A::Intent>) {
        for _ in 0..steps {
            self.one(own);
        }
        for held in std::mem::take(&mut self.held) {
            self.w.release(held);
        }
        if self.cut {
            self.w.mend(self.here, self.far);
        }
        self.w.settle();
        self.app.check_next_take().take();
    }

    fn one(&mut self, own: &impl Fn(&mut Self) -> Option<A::Intent>) {
        match self.rng.below(100) {
            0..30 => {
                if let Some(intent) = own(self) {
                    self.app.press_stale(intent);
                }
            }
            30..50 => {
                if let Some(act) = self.offered() {
                    self.app.press_stale(act);
                }
            }
            50..58 => self.write(),
            58..68 => self.agent_acts(),
            68..72 => {
                let news = self.news();
                self.app.host(news);
            }
            72..80 => {
                let ms = match self.rng.chance(100) {
                    true => 120_000,
                    false => self.rng.below(3_000) as Ms,
                };
                self.w.advance(ms);
            }
            80..85 => self.hold(),
            85..88 => {
                if !self.held.is_empty() {
                    let held = self.held.swap_remove(self.rng.below(self.held.len()));
                    // Only a call that was made can be lost.
                    match self.w.holds(&held) && self.rng.chance(500) {
                        true => self.w.lose(held),
                        false => self.w.release(held),
                    }
                }
            }
            88..91 => {
                match self.cut {
                    true => self.w.mend(self.here, self.far),
                    false => self.w.cut(self.here, self.far),
                }
                self.cut = !self.cut;
            }
            91..93 => {
                let machine = match self.phone || self.rng.chance(500) {
                    true => self.far,
                    false => self.here,
                };
                self.w.restart_daemon(machine);
            }
            93 => {
                let handle = self.app.handle();
                let app = std::mem::replace(&mut self.app, handle);
                self.app = self.w.relaunch_with(app, self.config.clone());
                self.app.hold_takes().check_one_take_in(CHECK_ONE_TAKE_IN);
            }
            _ => {}
        }
        // Mostly everything that is ready happens before the person does
        // the next thing; sometimes they are quicker than the devices.
        match self.rng.chance(700) {
            true => self.w.settle(),
            false => {
                for _ in 0..self.rng.below(4) {
                    self.w.step();
                }
            }
        }
        if self.rng.chance(300) {
            self.app.take();
        }
    }

    /// One of `of`, if there are any.
    pub fn pick<T: Clone>(&mut self, of: &[T]) -> Option<T> {
        match of.is_empty() {
            true => None,
            false => Some(of[self.rng.below(of.len())].clone()),
        }
    }

    /// The agents of both devices, as their hosts hold them.
    pub fn agents(&self) -> Vec<AgentKey> {
        let mut agents = self.far.agents();
        if !self.phone {
            agents.extend(self.here.agents());
        }
        agents
    }

    /// The chat of one of the agents, as the app names it.
    pub fn chat(&mut self) -> Option<ChatId> {
        let agent = self.pick(&self.agents())?;
        Some(self.here.chat(&agent))
    }

    /// What the screen offers that every app offers: something to press.
    fn offered(&mut self) -> Option<Act> {
        let screen = self.app.screen();
        let mut offers: Vec<&Offer> = Vec::new();
        for row in screen.agents.iter() {
            let menu = &row.menu;
            offers.extend([
                &menu.open,
                &menu.pin,
                &menu.unpin,
                &menu.settle,
                &menu.cancel_settle,
                &menu.put_back,
                &menu.rename,
                &menu.delete,
            ]);
        }
        let mut typed = Vec::new();
        for (chat, pane) in &screen.chats {
            composer_offers(&pane.composer, &mut offers);
            if let Some(asks) = &pane.asks {
                asks_offers(asks, &mut offers);
            }
            if let Some(terminals) = &pane.terminals {
                offers.extend([&terminals.open, &terminals.new, &terminals.dismiss]);
                if let Some(screen) = &terminals.screen {
                    typed.push((chat.clone(), screen.view));
                }
            }
        }
        let mut acts: Vec<Act> = offers
            .into_iter()
            .filter_map(|offer| match offer {
                Offer::Ready(act) => Some(act.clone()),
                _ => None,
            })
            .collect();
        // Keys at a terminal on screen, and the size it is drawn at.
        for (chat, view) in typed {
            let press = TerminalKeyPress::Text {
                text: "ls\r".into(),
            };
            acts.push(Act::Terminals(
                chat.clone(),
                TerminalsAct::Key { view, press },
            ));
            let sized = TerminalsAct::Sized {
                view,
                cols: 80,
                rows: 24,
            };
            acts.push(Act::Terminals(chat, sized));
        }
        self.pick(&acts)
    }

    /// Words typed into one of the fields on screen.
    fn write(&mut self) {
        let fields = self.app.screen().fields();
        let Some((field, _)) = self.pick(&fields) else {
            return;
        };
        let words = ["fix it", "", "/", "and the tests", "\n"];
        let words = self.pick(&words).unwrap_or_default();
        self.app.type_into(&field, words);
    }

    /// One of the agents is told something and says or does something, or
    /// a new one starts.
    fn agent_acts(&mut self) {
        let mut agents: Vec<(Machine, AgentKey)> = self
            .far
            .agents()
            .into_iter()
            .map(|a| (self.far, a))
            .collect();
        if !self.phone {
            agents.extend(self.here.agents().into_iter().map(|a| (self.here, a)));
        }
        let Some((machine, agent)) = self.pick(&agents) else {
            return;
        };
        let tool = Tool {
            name: None,
            class: ToolClass::Consequential,
            input: None,
            outcome: Default::default(),
            wait_for: None,
        };
        let steps = match self.rng.below(7) {
            0 => vec![Step::Text {
                chunks: vec!["Looking ".into(), "at it".into()],
            }],
            1 => vec![Step::TurnEnd],
            2 => vec![Step::Tool(tool)],
            3 => vec![Step::Ask(Ask::Permission(tool))],
            4 => {
                self.named += 1;
                let machine = match self.phone || self.rng.chance(500) {
                    true => self.far,
                    false => self.here,
                };
                machine.agent(&format!("agent-{}", self.named));
                return;
            }
            _ => vec![
                Step::Text {
                    chunks: vec!["done".into()],
                },
                Step::TurnEnd,
            ],
        };
        // A provider speaks in a turn something started: somebody at the
        // agent's device says something first, and it goes on from there.
        if machine.may_say(&agent, "go on") {
            machine.agent_does(&agent, &steps);
        }
    }

    /// What the platform says of the app.
    fn news(&mut self) -> HostNews {
        let yes = self.rng.chance(500);
        match self.rng.below(5) {
            0 => HostNews::Active(yes),
            1 => HostNews::Locked(yes),
            2 if self.phone => HostNews::Foreground(yes),
            3 => HostNews::Keys {
                at: None,
                asked: None,
            },
            _ => HostNews::Touched,
        }
    }

    /// The next call of a kind the app makes is held, before or after its
    /// host has it.
    fn hold(&mut self) {
        let kinds = [
            Kind::Inventory,
            Kind::Session,
            Kind::SendInput,
            Kind::CreateAgent,
            Kind::MarkSeen,
            Kind::SetFiling,
            Kind::ResumeAgent,
            Kind::DeleteAgent,
            Kind::CreateTerminal,
            Kind::AttachTerminal,
            Kind::Terminals,
        ];
        let kind = self.pick(&kinds).expect("kinds");
        let at = match self.rng.chance(500) {
            true => self.far,
            false => self.here,
        };
        let held = match self.rng.chance(500) {
            true => self.w.hold_request(&self.app, kind, at),
            false => self.w.hold_reply(&self.app, kind, at),
        };
        self.held.push(held);
    }
}

fn composer_offers<'a>(composer: &'a ComposerView, offers: &mut Vec<&'a Offer>) {
    offers.extend([
        &composer.send,
        &composer.send_once_attached,
        &composer.restart,
        &composer.stop,
        &composer.recall,
    ]);
    for queued in composer.queue.iter() {
        offers.extend([&queued.withdraw, &queued.send_now]);
    }
    for underway in composer.underway.iter() {
        offers.extend([&underway.resend, &underway.discard]);
    }
}

fn asks_offers<'a>(asks: &'a AsksView, offers: &mut Vec<&'a Offer>) {
    let answers = asks.main.iter().chain(&asks.others).chain(&asks.refusals);
    offers.extend(answers.map(|answer| &answer.press));
    offers.extend([
        &asks.refuse,
        &asks.reply,
        &asks.back,
        &asks.resend,
        &asks.discard,
    ]);
}
