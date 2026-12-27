use proptest::prelude::*;

use super::*;

#[derive(Clone, Debug, PartialEq)]
struct Made {
    need: Need,
    secrets: Vec<(String, Which)>,
    /// Two calls that need the same are still two.
    nonce: u8,
}

impl Call for Made {
    fn need(&self) -> Need {
        self.need.clone()
    }

    fn same(&self, other: &Self) -> bool {
        self == other
    }

    fn secrets(&self) -> impl Iterator<Item = (&str, Which)> {
        let secrets = self.secrets.iter();
        secrets.map(|(placeholder, which)| (placeholder.as_str(), which.clone()))
    }
}

/// A key says which answer brought it and for what.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    answer: RequestId,
    placeholder: String,
}

/// What the person gives, whatever was asked for.
const GIVEN: &str = "Hetzner, shop";

impl Given for Key {
    fn name(&self) -> &str {
        GIVEN
    }
}

#[derive(Clone, Debug)]
enum Event {
    Ask(Made),
    /// Allows the waiting call at this place, or one that is over.
    Allow(usize),
    AllowAgain(usize),
    Refuse(usize),
    Done(usize),
    Finished(usize),
    Stop(bool),
    Restarts,
}

fn site() -> impl Strategy<Value = String> {
    prop_oneof![Just("a.example".to_owned()), Just("b.example".to_owned())]
}

fn url() -> impl Strategy<Value = String> {
    prop_oneof![Just("/graphql".to_owned()), Just("/other".to_owned())]
}

fn need() -> impl Strategy<Value = Need> {
    prop_oneof![
        4 => site().prop_map(|site| Need::Reads { site }),
        2 => (site(), url()).prop_map(|(site, url)| Need::Queries { site, url }),
        2 => (site(), proptest::option::of(url()))
            .prop_map(|(site, queries)| Need::Changes { site, queries }),
        1 => Just(Need::Runs),
    ]
}

fn made() -> impl Strategy<Value = Made> {
    let saved = |name: &str| Which::Saved(name.to_owned());
    let new = |name: &str| Which::New(name.to_owned());
    let which = prop_oneof![
        Just(saved("Hetzner")),
        Just(saved("hetzner")),
        Just(new("Hetzner")),
        Just(saved(GIVEN)),
    ];
    let secrets = prop_oneof![
        4 => which.prop_map(|which| vec![("key", which)]),
        1 => Just(vec![("api", saved("Hetzner")), ("app", new("Sentry"))]),
    ];
    (need(), secrets, 0..3_u8).prop_map(|(need, secrets, nonce)| Made {
        need,
        secrets: secrets
            .into_iter()
            .map(|(placeholder, which)| (placeholder.to_owned(), which))
            .collect(),
        nonce,
    })
}

fn event() -> impl Strategy<Value = Event> {
    let at = 0..4_usize;
    prop_oneof![
        8 => made().prop_map(Event::Ask),
        6 => at.clone().prop_map(Event::Allow),
        1 => at.clone().prop_map(Event::AllowAgain),
        1 => at.clone().prop_map(Event::Refuse),
        4 => at.clone().prop_map(Event::Done),
        5 => at.prop_map(Event::Finished),
        1 => any::<bool>().prop_map(Event::Stop),
        1 => Just(Event::Restarts),
    ]
}

/// One answer, and whether anything may still be done under it.
struct Answer {
    call: Made,
    ended: bool,
}

/// Whether allowing `allowed` lets `call` be made too, from what the design
/// says of each kind.
fn lets(allowed: &Made, call: &Made) -> bool {
    match (&allowed.need, &call.need) {
        (Need::Reads { site: a } | Need::Changes { site: a, .. }, Need::Reads { site: b }) => {
            a == b
        }
        (Need::Queries { site: a, url: at }, Need::Queries { site: b, url })
        | (
            Need::Changes {
                site: a,
                queries: Some(at),
            },
            Need::Queries { site: b, url },
        ) => a == b && at == url,
        _ => false,
    }
}

#[derive(Default)]
struct World {
    uses: Uses<Made, Key>,
    ids: u8,
    answers: BTreeMap<RequestId, Answer>,
    /// Every call that was made after it waited.
    made: BTreeSet<RequestId>,
    /// Told to the agent, which is not done with it.
    told: Vec<RequestId>,
}

impl World {
    /// A call goes out with `keys`; `own` is its own answer, when it waited.
    fn goes_out(&mut self, call: &Made, keys: &BTreeMap<String, Key>, own: Option<RequestId>) {
        assert_eq!(keys.len(), call.secrets.len(), "a key for each secret");
        for (placeholder, which) in &call.secrets {
            let key = &keys[placeholder];
            let answer = self.answers.get(&key.answer).expect("an answer");
            let given = answer.call.secrets.iter();
            let mut given = given.filter(|(at, _)| *at == key.placeholder);
            let (_, given) = given.next().expect("the answer had this key");
            let by_its_name = *which == Which::Saved(GIVEN.to_owned());
            assert!(given == which || by_its_name, "the same secret");
            if own == Some(key.answer) {
                continue;
            }
            assert!(!answer.ended, "{call:?} under an answer that ended");
            assert!(lets(&answer.call, call), "{call:?} is not covered");
        }
        if let Some(own) = own {
            assert!(self.made.insert(own), "a call is made once");
        }
    }

    fn waits(&self, at: usize) -> Option<(RequestId, Made)> {
        let mut waiting = self.uses.calls().waiting.iter();
        waiting.nth(at).map(|(id, call)| (*id, call.clone()))
    }

    fn end_all(&mut self) {
        self.answers.values_mut().for_each(|one| one.ended = true);
    }

    fn step(&mut self, event: Event) {
        match event {
            Event::Ask(call) => {
                self.ids += 1;
                match self.uses.ask([self.ids; 16], call.clone()) {
                    Asked::Covered(keys) => self.goes_out(&call, &keys, None),
                    Asked::WaitsAlready(id) => {
                        assert!(
                            self.uses
                                .calls()
                                .waiting
                                .iter()
                                .any(|(at, one)| *at == id && *one == call)
                        );
                    }
                    Asked::Waits => assert_eq!(
                        self.uses.calls().waiting.last(),
                        Some(&([self.ids; 16], call)),
                        "the newest is last"
                    ),
                    Asked::TooMany => assert_eq!(self.uses.calls().waiting.len(), MOST_WAITING),
                }
            }
            Event::Allow(at) => {
                let Some((id, call)) = self.waits(at) else {
                    return;
                };
                let key = |(placeholder, _): &(String, Which)| {
                    let (answer, placeholder) = (id, placeholder.clone());
                    (
                        placeholder.clone(),
                        Key {
                            answer,
                            placeholder,
                        },
                    )
                };
                let mut short: BTreeMap<_, _> = call.secrets.iter().map(key).collect();
                let whole = short.clone();
                let (missing, _) = short.pop_first().expect("a call takes a key");
                let refused = self.uses.allow(id, short);
                assert_eq!(refused, Err(NotAllowed::NoKey(missing)));
                assert_eq!(self.waits(at), Some((id, call.clone())), "it still waits");

                let answer = Answer {
                    call,
                    ended: false,
                };
                self.answers.insert(id, answer);
                let all = self.uses.allow(id, whole).expect("it waits");
                assert_eq!(all[0].id, id);
                for one in all {
                    self.goes_out(&one.call, &one.keys, Some(one.id));
                    assert!(
                        self.uses
                            .calls()
                            .doing
                            .iter()
                            .any(|(doing, _)| *doing == one.id)
                    );
                    assert!(
                        !self
                            .uses
                            .calls()
                            .waiting
                            .iter()
                            .any(|(waits, _)| *waits == one.id)
                    );
                }
            }
            Event::AllowAgain(at) => {
                if let Some(id) = self.made.iter().nth(at) {
                    let again = self.uses.allow(*id, BTreeMap::new());
                    assert_eq!(again, Err(NotAllowed::NotWaiting));
                    assert_eq!(self.uses.refuse(*id), Err(NotAllowed::NotWaiting));
                }
            }
            Event::Refuse(at) => {
                if let Some((id, call)) = self.waits(at) {
                    assert_eq!(self.uses.refuse(id), Ok(call.clone()));
                    assert_eq!(self.uses.calls().refused.last(), Some(&(id, call)));
                    assert!(
                        !self
                            .uses
                            .calls()
                            .waiting
                            .iter()
                            .any(|(waits, _)| *waits == id)
                    );
                }
            }
            Event::Done(at) => {
                let calls = self.uses.calls().clone();
                if let Some((id, _)) = calls.doing.get(at) {
                    self.uses.done(*id);
                    self.told.push(*id);
                } else if let Some((id, _)) = calls.refused.get(at) {
                    self.uses.done(*id);
                    let left = &self.uses.calls().refused;
                    assert!(!left.iter().any(|(refused, _)| refused == id));
                }
            }
            Event::Finished(at) => {
                if at < self.told.len() {
                    let id = self.told.remove(at);
                    self.uses.finished(id);
                    if let Some(answer) = self.answers.get_mut(&id) {
                        answer.ended = true;
                    }
                }
            }
            Event::Stop(told) => {
                let before = self.uses.calls().clone();
                self.uses.stop(told);
                let after = self.uses.calls();
                assert_eq!((after.waiting.len(), &after.doing), (0, &before.doing));
                let told = usize::from(told);
                let waited = before.waiting.into_iter().take(told).collect();
                assert_eq!(after.refused, [before.refused, waited].concat());
                self.end_all();
            }
            Event::Restarts => {
                let calls = self.uses.calls().clone();
                self.uses = Uses::default();
                self.uses.restore(calls);
                self.end_all();
            }
        }
        let mut open = self.answers.values().filter(|one| !one.ended);
        assert_eq!(
            self.uses.reading().next().is_some(),
            open.any(|one| one.call.need != Need::Runs),
            "reading is open for as long as an answer holds, and no longer"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2_000, ..ProptestConfig::default() })]

    /// Whatever happens in whatever order, no key is used but one its person
    /// gave for that secret, under an answer that covers the call and has not
    /// ended, and no change or command is made twice.
    #[test]
    fn nothing_is_used_without_an_answer_that_covers_it(
        events in proptest::collection::vec(event(), 1..60)
    ) {
        let mut world = World::default();
        for event in events {
            world.step(event);
        }
    }
}

fn reads(site: &str, nonce: u8) -> Made {
    Made {
        need: Need::Reads {
            site: site.to_owned(),
        },
        secrets: vec![("key".to_owned(), Which::New("Hetzner".to_owned()))],
        nonce,
    }
}

fn given(answer: RequestId) -> BTreeMap<String, Key> {
    let placeholder = "key".to_owned();
    BTreeMap::from([(
        placeholder.clone(),
        Key {
            answer,
            placeholder,
        },
    )])
}

const ONE: RequestId = [1; 16];
const TWO: RequestId = [2; 16];

/// One answer does for every read that waits at that website and for those
/// that follow, until the agent has read what came of it and is done.
#[test]
fn an_allowed_read_opens_its_website_until_the_agent_is_done() {
    let mut uses = Uses::default();
    assert_eq!(uses.ask(ONE, reads("a.example", 1)), Asked::Waits);
    assert_eq!(uses.ask(TWO, reads("a.example", 2)), Asked::Waits);
    let all = uses.allow(ONE, given(ONE)).unwrap();
    assert_eq!(all.iter().map(|one| one.id).collect::<Vec<_>>(), [ONE, TWO]);
    assert_eq!(uses.awaited(), BTreeSet::from([ONE]));
    uses.finished(TWO);
    let covered = Asked::Covered(given(ONE));
    assert_eq!(uses.ask([3; 16], reads("a.example", 3)), covered);
    assert_eq!(uses.ask([4; 16], reads("b.example", 3)), Asked::Waits);
    uses.finished(ONE);
    assert_eq!(uses.ask([5; 16], reads("a.example", 3)), Asked::Waits);
}

#[test]
fn an_agent_that_asks_for_the_same_again_has_one_request() {
    let mut uses: Uses<Made, Key> = Uses::default();
    uses.ask(ONE, reads("a.example", 1));
    assert_eq!(
        uses.ask(TWO, reads("a.example", 1)),
        Asked::WaitsAlready(ONE)
    );
    for nonce in 2..=MOST_WAITING as u8 {
        assert_eq!(
            uses.ask([nonce; 16], reads("a.example", nonce)),
            Asked::Waits
        );
    }
    assert_eq!(uses.ask([99; 16], reads("a.example", 99)), Asked::TooMany);
}

/// The person may give another secret than was asked for. Reading goes on with
/// what they gave, by the words it was asked for with and by its own name.
#[test]
fn a_secret_that_was_given_is_known_by_its_own_name_too() {
    let mut uses = Uses::default();
    uses.ask(ONE, reads("a.example", 1));
    uses.allow(ONE, given(ONE)).unwrap();
    let by = |which: Which| Made {
        secrets: vec![("other".to_owned(), which)],
        ..reads("a.example", 2)
    };
    for (which, covered) in [
        (Which::New("Hetzner".to_owned()), true),
        (Which::Saved(GIVEN.to_owned()), true),
        (Which::Saved("Hetzner".to_owned()), false),
        (Which::New(GIVEN.to_owned()), false),
    ] {
        let keys = uses.covered(&by(which.clone()));
        assert_eq!(keys.is_some(), covered, "{which:?}");
    }
}

/// A key is for what its own answer opened: what another answer covers at the
/// same website doesn't keep it.
#[test]
fn one_key_is_not_kept_open_by_what_another_was_used_for() {
    let by = |name: &str, nonce| Made {
        secrets: vec![("key".to_owned(), Which::New(name.to_owned()))],
        ..reads("a.example", nonce)
    };
    let mut uses = Uses::default();
    uses.ask(ONE, by("Hetzner", 1));
    uses.ask(TWO, by("Sentry", 1));
    uses.ask([3; 16], by("Sentry", 2));
    uses.allow(ONE, given(ONE)).unwrap();
    let now = uses.allow(TWO, given(TWO)).unwrap();
    assert_eq!(now.len(), 2, "the third is covered by the second");
    uses.finished(ONE);
    assert_eq!(uses.covered(&by("Hetzner", 3)), None);
    assert!(uses.covered(&by("Sentry", 3)).is_some());
}
