//! What a device decides, against the pretend provider's rules: the
//! machine is a daemon that links a moment after it is told what to be.

use std::time::Duration;

use sandbox_core::device::{
    Asked, At, Device, Do, Done, Entry, Heard, Held, InLine, Ms, Next, NoToken, Seen, Trouble,
};
use sandbox_core::provider::{From, MachineName, Power, ProviderError, Size};
use sandbox_core::slots::Slots;

use crate::rules::{Answer, Call, Effect, Fault, Rules, Traits, Verb};

/// How long a machine that was told what to be takes to link.
const LINKS_AFTER: Ms = 3_000;

struct World {
    rules: Rules,
    entry: Entry,
    now: Ms,
    /// When each told machine links, which it never does while `mute`.
    links_at: Option<Ms>,
    mute: bool,
    /// What the device last heard of it as at work with, once it sleeps.
    at_work: Option<Heard>,
    resting: bool,
    /// The machine runs without the sandbox's disk, and says so when told.
    diskless: bool,
    /// Its own stop reaches the provider while it is next told.
    stops_as_told: bool,
    /// A link stays up over a machine that stands still.
    link_lasts: bool,
    /// So many listings to come leave the machine out.
    left_out: u8,
    /// The account gets no token for it.
    no_token: bool,
    /// Its computer, where it is on one, cannot be asked.
    computer: Option<Held>,
    /// The size its person has chosen by now.
    size: Option<Size>,
    /// The account began to pay.
    paid: bool,
    /// When its account was last connected.
    account_at: i64,
    done: Vec<Do>,
}

impl World {
    fn new(traits: Traits) -> World {
        World {
            rules: Rules::new(traits),
            entry: Entry::default(),
            now: 1_000,
            links_at: None,
            mute: false,
            at_work: None,
            resting: false,
            diskless: false,
            stops_as_told: false,
            link_lasts: false,
            left_out: 0,
            no_token: false,
            computer: None,
            size: None,
            paid: false,
            account_at: 0,
            done: Vec::new(),
        }
    }

    fn at(&self) -> Duration {
        Duration::from_millis(self.now)
    }

    fn effects(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Freeze { .. } if self.link_lasts => {}
                Effect::Freeze { .. } | Effect::Kill { .. } => self.links_at = None,
                _ => {}
            }
        }
    }

    fn linked(&self) -> bool {
        self.links_at.is_some_and(|at| at <= self.now)
    }

    fn seen(&self, wanted: bool) -> Seen {
        Seen {
            wanted,
            at_work: self.at_work.filter(|_| !self.linked()),
            has_task: wanted,
            linked: self.linked(),
            resting: self.linked() && self.resting,
            busy: self.linked() && !self.resting,
            computer: self.computer,
            size: self.size,
            paid: self.paid,
            account_at: self.account_at,
            ..Seen::default()
        }
    }

    fn call(&mut self, call: Call) -> Result<Answer, ProviderError> {
        let (answer, effects) = self.rules.ask(self.at(), &call);
        self.effects(effects);
        answer
    }

    fn does(&mut self, what: &Do) -> Result<Done, ProviderError> {
        self.done.push(what.clone());
        match what.clone() {
            Do::Name => {
                let size = self.size.unwrap_or(self.rules.facts().default_size);
                let named = || MachineName(format!("amux-a-{}", self.now));
                let asked = self.entry.asked.take();
                self.entry.asked = Some(Asked {
                    size,
                    ..asked.unwrap_or_else(|| Asked {
                        name: named(),
                        from: From::Base,
                        size,
                        seen: false,
                    })
                });
            }
            Do::KeepSeen => self.entry.asked.as_mut().unwrap().seen = true,
            Do::List => {
                return match self.call(Call::List)? {
                    Answer::Listing(mut listing) => {
                        if self.left_out > 0 {
                            self.left_out -= 1;
                            listing.machines.clear();
                        }
                        Ok(Done::Listed(listing))
                    }
                    other => panic!("{other:?}"),
                };
            }
            Do::Create(asked) => {
                self.call(Call::Create {
                    name: asked.name,
                    from: asked.from,
                    size: asked.size,
                    repository: String::new(),
                })?;
            }
            Do::Start(id, size) => {
                self.call(Call::Start { id, size })?;
            }
            Do::Stop(id) => {
                self.call(Call::Stop { id })?;
            }
            Do::Delete(id) => {
                self.call(Call::Delete { id })?;
            }
            Do::SetDeadline(id, from_now) => {
                self.call(Call::SetDeadline { id, from_now })?;
            }
            Do::Tell { .. } if self.no_token => {
                return Err(ProviderError::Plan {
                    said: "no Pro".into(),
                });
            }
            Do::Tell { id, .. } => {
                self.call(Call::Run { id: id.clone() })?;
                if std::mem::take(&mut self.stops_as_told) {
                    self.call(Call::Stop { id })?;
                }
                if self.diskless {
                    return Err(ProviderError::busy("no disk"));
                }
                self.resting = false;
                self.entry.told = true;
                if !self.mute && self.links_at.is_none() {
                    self.links_at = Some(self.now + LINKS_AFTER);
                }
            }
            Do::Forget => {}
        }
        Ok(Done::Done)
    }

    /// Lets `device` act, wanting the sandbox or not, until `until` holds or
    /// `patience` has gone by. Answers how long it took.
    fn run(
        &mut self,
        device: &mut Device,
        wanted: bool,
        patience: Ms,
        until: impl Fn(&World) -> bool,
    ) -> Option<Ms> {
        let from = self.now;
        let most = self.done.len() + 5_000;
        let mut rounds = 0;
        while self.now <= from + patience {
            rounds += 1;
            assert!(rounds < 50_000, "it waits without end");
            let passed = self.rules.pass(self.at());
            self.effects(passed);
            assert!(self.done.len() < most, "it goes round without end");
            if until(self) {
                return Some(self.now - from);
            }
            let facts = self.rules.facts().clone();
            match device.next(&self.entry, &self.seen(wanted), Some(&facts), self.now) {
                Next::Do(what) => match self.does(&what) {
                    Ok(done) => device.did(&self.entry, &facts, done, self.now),
                    Err(error) if self.no_token => {
                        device.refused(NoToken::NeedsPro, error.to_string(), self.now);
                    }
                    Err(error) => device.failed(error, self.now),
                },
                Next::Wait(at) => {
                    let links = self.links_at.filter(|at| *at > self.now);
                    let at = at.min(links.unwrap_or(at)).min(from + patience + 1);
                    self.now = at.max(self.now + 1);
                }
                Next::Rest => self.now += 500,
            }
        }
        None
    }

    fn power(&self) -> Option<Power> {
        let (answer, _) = self.rules.clone().ask(self.at(), &Call::List);
        match answer {
            Ok(Answer::Listing(listing)) => listing.machines.first().map(|machine| machine.power),
            _ => None,
        }
    }
}

const PATIENCE: Ms = 10 * 60_000;

/// Whatever answer is lost on the way up, one machine is made and it links.
#[test]
fn whichever_answer_is_lost_one_machine_comes_up() {
    for verb in [Verb::List, Verb::Create, Verb::Run] {
        for fault in [
            Fault::NeverHeard,
            Fault::AnswerLost,
            Fault::Late(Duration::from_secs(30)),
        ] {
            let mut world = World::new(crate::like_boat());
            world.rules.go_wrong(verb, fault);
            let took = world.run(&mut Device::default(), true, PATIENCE, World::linked);
            assert!(
                took.is_some_and(|took| took < 60_000),
                "{verb:?} {fault:?}: {took:?}"
            );
            // Whatever was late has arrived.
            let _ = world.run(&mut Device::default(), true, 60_000, |_| false);
            assert_eq!(world.rules.created.len(), 1, "{verb:?} {fault:?}");
        }
    }
}

/// A device that loses all it knew part way, at every step of the way, or
/// one that takes over from another there, does not make a second machine.
#[test]
fn a_device_that_starts_over_at_any_step_makes_no_second_machine() {
    for steps in 0..8 {
        let mut world = World::new(crate::like_boat());
        let _ = world.run(&mut Device::default(), true, PATIENCE, |world| {
            world.done.len() == steps || world.linked()
        });
        assert!(
            world
                .run(&mut Device::default(), true, PATIENCE, World::linked)
                .is_some()
        );
        assert_eq!(world.rules.created.len(), 1, "after {steps} steps");
    }
}

#[test]
fn a_sleeping_machine_is_started_and_told_and_one_falling_asleep_too() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    for asleep_for in [0, 5_000, 60_000, 20 * 60_000] {
        world.resting = true;
        let id = world
            .rules
            .id(&world.entry.asked.as_ref().unwrap().name)
            .unwrap();
        world.call(Call::Stop { id }).unwrap();
        world.done.clear();
        let _ = world.run(&mut device, false, asleep_for, |_| false);
        assert!(world.done.is_empty(), "nobody wanted it: {:?}", world.done);
        let took = world
            .run(&mut device, true, PATIENCE, |world| {
                world.linked() && !world.resting
            })
            .unwrap();
        assert!(took < 15_000, "{asleep_for} ms asleep took {took}");
        // It is told once it is up even when its link came back by itself.
        let _ = world.run(&mut device, true, 10_000, |_| false);
        assert!(world.done.iter().any(|did| matches!(did, Do::Tell { .. })));
    }
    assert_eq!(world.rules.created.len(), 1);
}

/// Gone is believed only of a machine that was there, from a proper answer,
/// and no other is made in its place.
#[test]
fn a_machine_that_vanished_is_not_made_again() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    let id = world
        .rules
        .id(&world.entry.asked.as_ref().unwrap().name)
        .unwrap();
    let effects = world.rules.vanish(&id);
    world.effects(effects);
    world.links_at = None;

    world.rules.refuse(Some(ProviderError::SignIn {
        said: "revoked".into(),
    }));
    let _ = world.run(&mut device, true, PATIENCE, |_| false);
    assert!(matches!(
        device.trouble(),
        Some(ProviderError::SignIn { .. })
    ));
    world.rules.refuse(None);
    let _ = world.run(&mut device, true, PATIENCE, |_| false);
    assert_eq!(device.trouble(), Some(&ProviderError::Gone));
    assert_eq!(world.rules.created.len(), 1);
}

/// Somebody deletes it in the provider's console while it is up. Its link says
/// nothing of that at first, and nobody asks for it: it is said to be gone soon
/// after the link is found dead.
#[test]
fn a_machine_that_vanished_while_it_was_up_is_said_to_be_gone_unasked() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    let id = world.rules.id(&world.entry.asked.as_ref().unwrap().name);
    world.rules.vanish(&id.unwrap());
    let stands = |world: &World, device: &Device| {
        let stands = device.stands(&world.seen(false), true, world.now);
        (stands.at, stands.trouble)
    };
    let _ = world.run(&mut device, false, 30_000, |_| false);
    assert_eq!(stands(&world, &device), (At::Awake, None));
    world.links_at = None;
    let _ = world.run(&mut device, false, 15_000, |_| false);
    assert_eq!(stands(&world, &device), (At::Gone, Some(Trouble::Gone)));
}

/// Nobody asks for it, so its provider isn't asked either.
#[test]
fn a_refused_key_is_no_trouble_once_its_account_has_another() {
    for refusal in [
        ProviderError::SignIn {
            said: "revoked".into(),
        },
        ProviderError::Plan {
            said: "pay first".into(),
        },
    ] {
        let mut world = World::new(crate::like_boat());
        let mut device = Device::default();
        world.rules.refuse(Some(refusal.clone()));
        let _ = world.run(&mut device, true, 60_000, |_| false);
        let _ = world.run(&mut device, false, 60_000, |_| false);
        assert_eq!(device.trouble(), Some(&refusal));
        world.rules.refuse(None);
        world.account_at += 1;
        world.done.clear();
        let _ = world.run(&mut device, false, 60_000, |_| false);
        assert_eq!(device.trouble(), None);
        assert_eq!(world.done, []);
    }
}

#[test]
fn a_deleted_sandbox_leaves_no_machine_when_the_delete_went_wrong() {
    for fault in [Fault::NeverHeard, Fault::AnswerLost] {
        let mut world = World::new(crate::like_boat());
        let mut device = Device::default();
        world
            .run(&mut device, true, PATIENCE, World::linked)
            .unwrap();
        world.entry.deleted = true;
        world.rules.go_wrong(Verb::Delete, fault);
        let forgot = |world: &World| world.done.last() == Some(&Do::Forget);
        assert!(world.run(&mut device, false, PATIENCE, forgot).is_some());
        assert_eq!(world.power(), None);
    }
}

/// One that runs and never links is restarted once, then left running and
/// told again now and then.
#[test]
fn a_machine_that_never_links_is_restarted_once() {
    let mut world = World::new(crate::like_boat());
    world.mute = true;
    let _ = world.run(&mut Device::default(), true, 3 * PATIENCE, |_| false);
    let tells = world.done.iter().filter_map(|did| match did {
        Do::Tell { fresh_token, .. } => Some(*fresh_token),
        _ => None,
    });
    let tells: Vec<bool> = tells.collect();
    assert!(!tells[0], "its first token is as good as any");
    assert!(tells[1], "one it never linked with may have been ended");
    let stops = world.done.iter().filter(|did| matches!(did, Do::Stop(_)));
    assert_eq!(stops.count(), 1);
    assert_eq!(world.power(), Some(Power::Running));
}

/// A machine that comes back without its disk is asked again and again, and
/// only when it stays so is that said. It is not made afresh.
#[test]
fn a_machine_without_its_disk_is_waited_for_and_then_told_of() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    let id = world.rules.id(&world.entry.asked.as_ref().unwrap().name);
    world.resting = true;
    world.call(Call::Stop { id: id.unwrap() }).unwrap();
    let _ = world.run(&mut device, false, 20 * 60_000, |_| false);
    world.diskless = true;
    let mut device = Device::default();
    let _ = world.run(&mut device, true, 60_000, |_| false);
    assert_eq!(device.trouble(), None);
    let _ = world.run(&mut device, true, 3 * 60_000, |_| false);
    assert!(
        matches!(device.trouble(), Some(ProviderError::Busy { said, .. }) if said == "no disk")
    );
    world.diskless = false;
    world
        .run(&mut device, true, 20_000, World::linked)
        .expect("it is told once its disk is back");
    assert_eq!(device.trouble(), None);
    assert_eq!(world.rules.created.len(), 1);
}

/// The person changes their mind once it is starting. Left there, it would
/// run to its provider's limit: it is told what it is, and so when to sleep.
#[test]
fn a_machine_started_for_nothing_is_told_all_the_same() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, |world| {
            world.done.iter().any(|did| matches!(did, Do::Create(_)))
        })
        .unwrap();
    world
        .run(&mut device, false, PATIENCE, World::linked)
        .expect("it is told");
    // News for it later does not have it started again.
    world.resting = true;
    let id = world.rules.id(&world.entry.asked.as_ref().unwrap().name);
    world.call(Call::Stop { id: id.unwrap() }).unwrap();
    let _ = world.run(&mut device, false, 60_000, |_| false);
    world.done.clear();
    device.has_news();
    let _ = world.run(&mut device, false, 60_000, |_| false);
    assert_eq!(world.done, []);
}

/// It was at work when last heard of, and says so again each time it is
/// looked at: it is started once to hear more, not for good. What it said
/// since, or somebody asking, has it started again.
#[test]
fn a_machine_with_nothing_new_to_say_is_started_for_that_once() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    let id = world.rules.id(&world.entry.asked.as_ref().unwrap().name);
    let id = id.unwrap();
    let starts = |world: &mut World, device: &mut Device, behind, wanted: bool| {
        world.done.clear();
        for _ in 0..3 {
            world.resting = true;
            world.call(Call::Stop { id: id.clone() }).unwrap();
            world.at_work = Some(behind);
            let _ = world.run(device, wanted, 10 * 60_000, World::linked);
            // It has something to do once it is told, and rests again.
            let _ = world.run(device, wanted, 60_000, |_| false);
        }
        let start = |what: &&Do| matches!(what, Do::Start(..));
        world.done.iter().filter(start).count()
    };
    assert_eq!(starts(&mut world, &mut device, (1, 5), false), 1);
    assert_eq!(starts(&mut world, &mut device, (1, 6), false), 1);
    assert_eq!(starts(&mut world, &mut device, (1, 6), true), 3);
    assert_eq!(starts(&mut world, &mut device, (1, 6), false), 1);
}

/// The person writes to a task from another device before the one they started
/// it on has asked for a machine.
#[test]
fn only_the_device_with_the_task_makes_its_machine() {
    let mut world = World::new(crate::like_boat());
    let mut other = Device::default();
    let seen = Seen {
        wanted: true,
        ..Seen::default()
    };
    let facts = world.rules.facts().clone();
    let next = |device: &mut Device, world: &World| {
        device.next(&world.entry, &seen, Some(&facts), world.now)
    };
    assert_eq!(next(&mut other, &world), Next::Rest);
    world.does(&Do::Name).unwrap();
    assert_eq!(next(&mut other, &world), Next::Rest);
    world.entry.told = true;
    assert_eq!(next(&mut other, &world), Next::Do(Do::List));
}

/// One device starts a machine that cannot stop itself. It comes up at rest,
/// as it slept, and links to another device that does not want it: that one
/// leaves it for as long as telling it may take.
#[test]
fn a_machine_another_device_just_started_is_not_stopped() {
    let mut world = World::new(crate::like_e2b());
    let mut wakes = Device::default();
    world
        .run(&mut wakes, true, PATIENCE, World::linked)
        .unwrap();
    world.resting = true;
    let id = world.rules.id(&world.entry.asked.as_ref().unwrap().name);
    let id = id.unwrap();
    let size = world.rules.facts().default_size;
    world.call(Call::Stop { id: id.clone() }).unwrap();
    world.now += 60_000;
    let passed = world.rules.pass(world.at());
    world.effects(passed);
    world.call(Call::Start { id, size }).unwrap();
    world.links_at = Some(world.now);
    world.done.clear();
    let _ = world.run(&mut Device::default(), false, 20_000, |_| false);
    assert_eq!(world.done, []);
    assert_eq!(world.power(), Some(Power::Running));
}

/// A machine whose disk came back empty takes nothing it is told. It is
/// stopped after a while and left, with the reason, until the person asks
/// again; it is neither deleted nor made afresh.
#[test]
fn a_machine_that_never_takes_what_it_is_told_is_let_go() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    let id = world.rules.id(&world.entry.asked.as_ref().unwrap().name);
    world.resting = true;
    world.call(Call::Stop { id: id.unwrap() }).unwrap();
    let _ = world.run(&mut device, false, 20 * 60_000, |_| false);
    world.diskless = true;
    let _ = world.run(&mut device, true, 5 * 60_000, |_| false);
    assert_eq!(told(&world, &device), Some(Trouble::Busy));
    let _ = world.run(&mut device, true, 15 * 60_000, |_| false);
    assert_eq!(told(&world, &device), Some(Trouble::NeverAnswered));
    assert_eq!(world.power(), Some(Power::Asleep));
    world.done.clear();
    let _ = world.run(&mut device, true, 5 * 60 * 60_000, |_| false);
    assert!(world.done.is_empty(), "{:?}", world.done);
    assert!(
        matches!(device.trouble(), Some(ProviderError::Busy { said, .. }) if said == "no disk")
    );

    world.diskless = false;
    device.try_now();
    world
        .run(&mut device, true, 60_000, World::linked)
        .expect("asked again, it is tried again");
    assert_eq!(device.trouble(), None);
    assert_eq!(world.rules.created.len(), 1);
}

/// One that takes what it is told, never links and falls asleep by itself is
/// started again for a while, and then left until its person asks again. How
/// often it took what it was told, or slept, makes no difference, and it is on
/// its way all along: whoever counts from its first start does not begin again
/// at each.
#[test]
fn a_machine_that_falls_asleep_without_ever_linking_is_let_go() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    let started = |world: &World| {
        let starts = world.done.iter();
        starts.filter(|did| matches!(did, Do::Start(..))).count()
    };
    // Its machine goes to sleep two minutes after it was last told.
    let hours = |world: &mut World, device: &mut Device, hours: Ms| {
        let until = world.now + hours * 60 * 60_000;
        while world.now < until {
            let _ = world.run(device, true, 40_000, |_| false);
            let stands = device.stands(&world.seen(true), true, world.now);
            match device.given_up() {
                false => assert_eq!(
                    (stands.at, stands.trouble, stands.starting_since),
                    (At::Starting, None, Some(1_000))
                ),
                true => assert_eq!(
                    (stands.at, stands.trouble),
                    (At::Asleep, Some(Trouble::NeverAnswered))
                ),
            }
            if world.power() == Some(Power::Running) {
                let id = world.rules.id(&world.entry.asked.as_ref().unwrap().name);
                world.call(Call::Stop { id: id.unwrap() }).unwrap();
            }
        }
    };
    world.mute = true;
    hours(&mut world, &mut device, 1);
    assert!(device.given_up());
    assert_eq!(world.power(), Some(Power::Asleep));
    let before = started(&world);
    assert!(before > 1, "it was started again at first");
    hours(&mut world, &mut device, 5);
    assert_eq!(started(&world), before);

    // As when the chat is opened again the next day.
    let _ = world.run(&mut device, false, 60_000, |_| false);
    hours(&mut world, &mut device, 1);
    assert_eq!(started(&world), before, "looking is not asking");

    world.mute = false;
    device.try_now();
    let linked = world.run(&mut device, true, 60_000, World::linked);
    linked.expect("asked again, it is tried again");
    assert!(!device.given_up());
    assert_eq!(device.trouble(), None);
}

/// Nobody waits for it, but it was at work when it was last heard: it is
/// started to say more, never links and sleeps again. That it runs in between
/// does not begin its count anew, or it would be started for ever.
#[test]
fn a_machine_started_to_say_more_that_never_links_is_let_go() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    let linked = world.run(&mut device, true, PATIENCE, World::linked);
    linked.unwrap();
    let id = world.rules.id(&world.entry.asked.as_ref().unwrap().name);
    let id = id.unwrap();
    world.at_work = Some((1, 5));
    world.mute = true;
    world.links_at = None;
    world.call(Call::Stop { id: id.clone() }).unwrap();
    world.done.clear();
    // Its machine goes to sleep by itself, two minutes after it was told.
    let hours = |world: &mut World, device: &mut Device, hours: Ms| {
        let until = world.now + hours * 60 * 60_000;
        while world.now < until {
            let _ = world.run(device, false, 2 * 60_000, |_| false);
            if world.power() == Some(Power::Running) {
                world.call(Call::Stop { id: id.clone() }).unwrap();
            }
        }
        let starts = world.done.iter();
        starts.filter(|did| matches!(did, Do::Start(..))).count()
    };
    let before = hours(&mut world, &mut device, 1);
    assert!(before > 1, "it was started again at first");
    assert_eq!(hours(&mut world, &mut device, 5), before);
    assert!(device.given_up());
    assert_eq!(world.power(), Some(Power::Asleep));

    world.mute = false;
    device.try_now();
    let linked = world.run(&mut device, false, 60_000, World::linked);
    linked.expect("asked again, it is tried again");
    assert!(!device.given_up());
}

/// A machine that was started and then has no token to link with, its account
/// having lapsed, is stopped at once and costs nothing for as long as that is
/// so, whoever waits for it. It is up again once that has changed.
#[test]
fn a_machine_whose_token_is_refused_is_let_go() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    world.no_token = true;
    let _ = world.run(&mut device, true, 60_000, |_| false);
    assert_eq!(world.power(), Some(Power::Asleep));
    world.done.clear();
    let _ = world.run(&mut device, true, 5 * 60 * 60_000, |_| false);
    assert!(world.done.is_empty(), "{:?}", world.done);
    assert!(matches!(
        device.trouble(),
        Some(ProviderError::Plan { said }) if said == "no Pro"
    ));

    let stands = device.stands(&world.seen(true), true, world.now);
    assert_eq!(
        (stands.at, stands.trouble),
        (At::Asleep, Some(Trouble::NeedsPro))
    );

    world.no_token = false;
    world.paid = true;
    world
        .run(&mut device, true, 60_000, World::linked)
        .expect("it is tried again");
    assert_eq!(world.rules.created.len(), 1);
}

/// A link can outlast a short sleep. Another device that wakes the machine
/// then, and goes away before it has said a word to it, leaves it running
/// with nobody to stop it but the device that is still linked.
#[test]
fn a_machine_woken_behind_a_link_that_lasted_is_stopped_again() {
    let mut world = World::new(crate::like_e2b());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    world.resting = true;
    let linked = world.links_at;
    let asleep = |world: &World| world.power() == Some(Power::Asleep);
    world.run(&mut device, false, PATIENCE, asleep).unwrap();
    world.links_at = linked;
    let _ = world.run(&mut device, false, 10_000, |_| false);
    let id = world.rules.id(&world.entry.asked.as_ref().unwrap().name);
    let size = world.rules.facts().default_size;
    let id = id.unwrap();
    world.call(Call::Start { id, size }).unwrap();
    let running = |world: &World| world.power() == Some(Power::Running);
    let _ = world.run(&mut Device::default(), false, 10_000, running);
    assert!(running(&world));
    world.links_at = linked;
    world
        .run(&mut device, false, PATIENCE, asleep)
        .expect("nobody wants it");
}

/// Where a machine cannot stop itself, a linked device does it once it has
/// rested a while, and moves its deadline while it works.
#[test]
fn a_device_stops_and_keeps_up_a_machine_that_cannot_itself() {
    let mut world = World::new(crate::like_e2b());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    let _ = world.run(&mut device, false, 5 * 60 * 60_000, |_| false);
    assert_eq!(world.power(), Some(Power::Running), "it was at work");
    world.resting = true;
    let _ = world.run(&mut device, false, 40_000, |_| false);
    assert_eq!(world.power(), Some(Power::Asleep));
}

/// The sandbox took what it was told, and the stop it had asked for just
/// before is still coming. Its link says nothing of that for half a minute.
#[test]
fn a_machine_told_as_its_stop_was_under_way_is_started_again() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    world.resting = true;
    world.link_lasts = true;
    world.stops_as_told = true;
    // Past when the stop is done.
    let _ = world.run(&mut device, true, 40_000, |_| false);
    assert!(!world.stops_as_told, "it was told: {:?}", world.done);
    assert_eq!(world.power(), Some(Power::Running), "{:?}", world.done);
}

/// Whoever wanted it had only a message for it, and lets go as soon as that
/// is taken: the turn it began is not left standing still.
#[test]
fn a_machine_nobody_wants_once_it_was_told_is_started_again_too() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    world.resting = true;
    world.link_lasts = true;
    world.stops_as_told = true;
    let told = world.run(&mut device, true, 40_000, |world| !world.stops_as_told);
    assert!(told.is_some(), "it was told: {:?}", world.done);
    let _ = world.run(&mut device, false, 40_000, |_| false);
    assert_eq!(world.power(), Some(Power::Running), "{:?}", world.done);
}

/// A provider leaves a machine out of some listings just after it is made.
/// A device that looks then does not call it lost.
#[test]
fn a_machine_left_out_of_a_few_listings_is_not_lost() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    let linked = |world: &World| world.entry.asked.as_ref().is_some_and(|asked| asked.seen);
    world.run(&mut device, true, PATIENCE, linked).unwrap();
    world.left_out = 4;
    let mut another = Device::default();
    for device in [&mut device, &mut another] {
        let up = world.run(device, true, PATIENCE, World::linked);
        assert!(up.is_some(), "{:?}", world.done);
        assert_eq!(device.trouble(), None);
    }
    assert_eq!(world.rules.created.len(), 1);
}

/// Its provider stops a machine at its limit in the middle of a turn. A
/// device that heard it at work last finds that out when the link goes, and
/// starts it again though nobody asks for it.
#[test]
fn a_machine_stopped_at_its_limit_is_started_again() {
    let mut world = World::new(crate::like_e2b());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    let id = world
        .rules
        .id(&world.entry.asked.as_ref().unwrap().name)
        .unwrap();
    let _ = world.run(&mut device, false, 60_000, |_| false);
    world.call(Call::Stop { id }).unwrap();
    world.links_at = None;
    let asked = world.done.len();
    let _ = world.run(&mut device, false, 5_000, |_| false);
    assert_eq!(world.done[asked..], [Do::List]);
    assert_ne!(device.power(), Some(Power::Running));
    // Only one that is seen not to run is taken to have more to say.
    world.at_work = Some((1, 1));
    let up = world.run(&mut device, false, PATIENCE, World::linked);
    assert!(up.is_some(), "{:?}", world.done);
}

/// Starts as many tasks at one account, each at work for a minute, while
/// `meanwhile` happens to the account. Answers when all were done.
fn does_tasks(count: usize, rules: &mut Rules, meanwhile: impl Fn(Ms, &mut Rules)) -> Ms {
    let facts = rules.facts().clone();
    let mut slots = Slots::default();
    let mut tasks: Vec<(Device, Entry, Option<Ms>)> = vec![Default::default(); count];
    let seen = |turn| Seen {
        wanted: true,
        has_task: true,
        turn,
        ..Seen::default()
    };
    let is_done = |entry: &Entry| entry.told;
    let mut now = 1_000;
    while !tasks
        .iter()
        .all(|(_, entry, until)| is_done(entry) && until.is_none())
    {
        assert!(now < 60 * 60_000, "some never got a place");
        let at = Duration::from_millis(now);
        meanwhile(now, rules);
        rules.pass(at);
        for (who, (device, entry, until)) in tasks.iter_mut().enumerate() {
            let name = MachineName(format!("amux-{who}"));
            if is_done(entry) {
                if until.is_some_and(|until| until <= now) {
                    let id = rules.id(&name).unwrap();
                    rules.ask(at, &Call::Stop { id }).0.unwrap();
                    *until = None;
                }
                continue;
            }
            let seen = seen(slots.turn(who, now));
            let next = device.next(entry, &seen, Some(&facts), now);
            if device.in_line(entry, &seen, Some(&facts), now) == InLine::Joins {
                slots.joins(who);
            }
            let Next::Do(what) = next else { continue };
            let asks = match &what {
                Do::Name => {
                    entry.asked = Some(Asked {
                        name,
                        from: From::Base,
                        size: facts.default_size,
                        seen: false,
                    });
                    None
                }
                Do::KeepSeen => {
                    entry.asked.as_mut().unwrap().seen = true;
                    None
                }
                Do::List => Some(Call::List),
                Do::Create(asked) => Some(Call::Create {
                    name: asked.name.clone(),
                    from: asked.from.clone(),
                    size: asked.size,
                    repository: String::new(),
                }),
                Do::Tell { id, .. } => Some(Call::Run { id: id.clone() }),
                other => panic!("{other:?}"),
            };
            let answer = asks.map(|call| rules.ask(at, &call).0);
            let done = match answer {
                Some(Err(error)) => {
                    if let ProviderError::TooManyAwake { said } = &error {
                        slots.refused(who, said.clone(), &facts, now);
                    }
                    device.failed(error, now);
                    continue;
                }
                Some(Ok(Answer::Listing(listing))) => {
                    slots.listed(&listing, now);
                    Done::Listed(listing)
                }
                _ => Done::Done,
            };
            match what {
                Do::Create(_) => slots.started(who, now),
                Do::Tell { .. } => {
                    entry.told = true;
                    *until = Some(now + 60_000);
                }
                _ => {}
            }
            device.did(entry, &facts, done, now);
        }
        now += 100;
    }
    now
}

/// A plan with two machines at once, and five starts a minute, in which it
/// counts those it refused.
#[test]
fn ten_tasks_get_by_with_two_places_and_hardly_more_starts_than_ten() {
    let mut rules = Rules::new(Traits {
        most_awake: 2,
        starts_within: Some((5, Duration::from_secs(60))),
        ..crate::like_boat()
    });
    let took = does_tasks(10, &mut rules, |_, _| {});
    assert_eq!(rules.created.len(), 10);
    let starts = rules.starts.len();
    assert!(starts <= 13, "{starts} starts");
    // Five pairs, each up for a minute, asleep after twenty seconds, and
    // seen to be within five.
    assert!(took < 9 * 60_000, "it took {} s", took / 1_000);
}

/// The other programs of a person's own computer have its memory for ten
/// minutes. Nothing in its list says when they let go of it.
#[test]
fn a_task_starts_soon_after_a_computers_own_programs_let_go_of_memory() {
    const FREE_AT: Ms = 10 * 60_000;
    let boat = crate::like_boat();
    let mut rules = Rules::new(Traits {
        facts: sandbox_core::provider::Facts {
            counts_refused: false,
            ..boat.facts
        },
        most_awake: 0,
        ..boat
    });
    does_tasks(1, &mut rules, |now, rules| {
        rules.allows(usize::from(now >= FREE_AT));
    });
    let started = rules.starts.last().unwrap().1.as_millis() as Ms;
    assert!((FREE_AT..FREE_AT + 5_000).contains(&started), "{started}");
}

/// What is in its way, as its person is told, while it is wanted.
fn told(world: &World, device: &Device) -> Option<Trouble> {
    device.stands(&world.seen(true), true, world.now).trouble
}

/// What the person hears of it at each change, from when it is wanted.
fn hears(world: &mut World, device: &mut Device, patience: Ms) -> Vec<(Ms, Option<Trouble>)> {
    let from = world.now;
    let mut heard = vec![(0, None)];
    while world.now < from + patience && !world.linked() {
        let _ = world.run(device, true, 500, World::linked);
        let now = told(world, device);
        if heard.last().unwrap().1 != now {
            heard.push(((world.now - from) / 1_000, now));
        }
    }
    heard
}

#[test]
fn starts_used_up_are_told_with_when_the_next_is_to_be_had() {
    const HOUR: Ms = 60 * 60_000;
    let mut world = World::new(Traits {
        starts_within: Some((1, Duration::from_millis(HOUR))),
        ..crate::like_boat()
    });
    // Another sandbox had the one there is, ten minutes ago.
    let used = (MachineName("another".into()), world.at());
    world.rules.starts.push(used);
    let next = world.now + HOUR;
    world.now += 10 * 60_000;
    let mut device = Device::default();
    let heard = hears(&mut world, &mut device, 30 * 60_000);
    assert!(
        matches!(heard[..], [_, (0, Some(Trouble::StartsUsed))]),
        "once, and it stays: {heard:?}"
    );
    let starts_from = |world: &World, device: &Device| {
        let stands = device.stands(&world.seen(true), true, world.now);
        stands.starts_from
    };
    let from = starts_from(&world, &device).unwrap();
    assert!((next..next + 1_000).contains(&from), "{from}, not {next}");
    let starts = |world: &World| {
        let asks = |did: &&Do| matches!(did, Do::Create(_));
        world.done.iter().filter(asks).count()
    };
    assert_eq!(starts(&world), 1, "it is not asked again until then");

    // They changed their plan, and that has not got through yet.
    device.try_now();
    assert_eq!(told(&world, &device), None);
    let _ = world.run(&mut device, true, 60_000, World::linked);
    assert_eq!(starts(&world), 2, "one press is one try");
    assert_eq!(
        starts_from(&world, &device).map(|at| at / 1_000),
        Some(from / 1_000)
    );

    world
        .run(&mut device, true, HOUR, World::linked)
        .expect("it starts by itself once it may");
    assert!(world.now < next + 60_000);
    assert_eq!(device.trouble(), None);
}

/// The starts of a minute are soon to be had again.
#[test]
fn a_provider_that_is_busy_for_less_than_a_minute_is_not_told_of() {
    let mut world = World::new(Traits {
        starts_within: Some((1, Duration::from_secs(50))),
        ..crate::like_boat()
    });
    let used = (MachineName("another".into()), world.at());
    world.rules.starts.push(used);
    let mut device = Device::default();
    let heard = hears(&mut world, &mut device, 58_000);
    assert_eq!(heard, [(0, None)]);
    assert!(world.linked());
}

#[test]
fn a_provider_that_stays_busy_is_told_of_after_a_minute_and_until_it_starts() {
    let mut world = World::new(crate::like_boat());
    let full = ProviderError::Busy {
        retry_after: None,
        said: "no machine is free".into(),
        quoted: true,
    };
    world.rules.refuse(Some(full));
    let mut device = Device::default();
    let heard = hears(&mut world, &mut device, 5 * 60_000);
    assert_eq!(heard, [(0, None), (60, Some(Trouble::Busy))]);
    // What it says then is said at once after the person asked for it again.
    device.try_now();
    let _ = world.run(&mut device, true, 3_000, World::linked);
    assert_eq!(told(&world, &device), Some(Trouble::Busy));
    world.rules.refuse(None);
    world
        .run(&mut device, true, 2 * 60_000, World::linked)
        .unwrap();
    assert_eq!(device.trouble(), None);
}

/// A sandbox nobody waits for any more is not said to wait.
#[test]
fn a_start_nobody_wants_any_more_is_in_no_trouble() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    world
        .run(&mut device, true, PATIENCE, World::linked)
        .unwrap();
    world.resting = true;
    let id = world.rules.id(&world.entry.asked.as_ref().unwrap().name);
    world.call(Call::Stop { id: id.unwrap() }).unwrap();
    let _ = world.run(&mut device, false, 5_000, |_| false);
    world.rules.refuse(Some(ProviderError::StartsUsed {
        retry_after: Duration::from_secs(3_600),
        said: String::new(),
    }));
    let _ = world.run(&mut device, true, 5_000, |_| false);
    assert_eq!(told(&world, &device), Some(Trouble::StartsUsed));
    let _ = world.run(&mut device, false, 5_000, |_| false);
    assert_eq!(device.trouble(), None);
}

/// Its person chose a size the account may not have, and then one it may.
#[test]
fn a_size_that_is_refused_is_made_at_the_one_chosen_since() {
    let mut world = World::new(crate::like_boat());
    let mut device = Device::default();
    let size = |memory_gb| Size { cpus: 2, memory_gb };
    world.size = Some(size(16));
    world.rules.go_wrong(Verb::Create, Fault::Refused);
    let _ = world.run(&mut device, true, 20_000, |_| false);
    assert_eq!(told(&world, &device), Some(Trouble::Refused));
    let name = world.entry.asked.as_ref().unwrap().name.clone();

    world.size = Some(size(4));
    world
        .run(&mut device, true, 15_000, World::linked)
        .expect("it does not wait to be asked again");
    let asked = world.entry.asked.as_ref().unwrap();
    assert_eq!((&asked.name, asked.size), (&name, size(4)));
    assert_eq!(world.rules.created.len(), 1);
}

/// A computer that cannot be asked is not, and what waits for it starts as soon
/// as it can be. Its person is told what it waits for from the first moment.
#[test]
fn a_computer_that_is_offline_is_waited_for() {
    for (held, trouble) in [
        (Held::Offline, Trouble::DeviceOffline),
        (Held::GettingReady, Trouble::DeviceGettingReady),
    ] {
        let mut world = World::new(crate::like_boat());
        let mut device = Device::default();
        world.computer = Some(held);
        let heard = hears(&mut world, &mut device, 60 * 60_000);
        assert!(
            matches!(heard[..], [_, (0..=1, Some(told))] if told == trouble),
            "{heard:?}"
        );
        assert!(world.done.is_empty(), "{:?}", world.done);
        world.computer = None;
        world
            .run(&mut device, true, 15_000, World::linked)
            .expect("it starts by itself");
        assert_eq!(told(&world, &device), None);
    }
}

/// Its account was disconnected: nothing is asked, and that is said.
#[test]
fn one_whose_account_is_gone_is_left_alone() {
    let world = World::new(crate::like_boat());
    let mut device = Device::default();
    let seen = world.seen(true);
    assert_eq!(device.next(&world.entry, &seen, None, 0), Next::Rest);
    let line = device.in_line(&world.entry, &seen, None, 0);
    assert_eq!(line, InLine::Leaves);
    let stands = device.stands(&seen, false, 0);
    assert_eq!(
        (stands.trouble, stands.quoted),
        (Some(Trouble::SignIn), false)
    );
}
