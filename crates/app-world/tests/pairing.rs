//! Devices that are not paired yet, and what it takes for them to be.

use app_core::kit::calls::Carried;
use app_core::kit::{Address, CallId, Failure, Output};
use app_test::TestApp;
use app_world::{Machine, World};
use wire::ask_to_pair_response::News as AskNews;
use wire::invite_response::News as InviteNews;
use wire::pairing_error::Reason;

use crate::probe::{AllHeard, Do, Heard, Probe, ask};

const SEC: i64 = 1_000;

/// Two machines on one network, and an app on each.
struct Two {
    w: World,
    laptop: Machine,
    studio: Machine,
    here: TestApp<Probe>,
    there: TestApp<Probe>,
}

fn two(seed: u64) -> Two {
    let mut w = World::new(seed);
    let laptop = w.machine("laptop");
    let studio = w.machine("studio");
    w.nearby(laptop, studio);
    let here = w.attach(laptop);
    let there = w.attach(studio);
    Two {
        w,
        laptop,
        studio,
        here,
        there,
    }
}

fn own(on: Machine) -> Address {
    Address::Profile(on.profile())
}

fn opens<R: Carried>(app: &mut TestApp<Probe>, to: Address, request: R) -> CallId {
    let before = app.asked().len();
    app.press_stale(Do::Follow(to, request.request()));
    match &app.asked()[before..] {
        [Output::Open { call, .. }] => *call,
        other => panic!("one stream was opened: {other:?}"),
    }
}

fn said<R: Carried>(app: &TestApp<Probe>, of: CallId) -> Vec<R::Answer> {
    let AllHeard(heard) = app.screen();
    let of_it = heard.iter().filter(|(call, _)| *call == of);
    let said = of_it.filter_map(|(_, heard)| match heard {
        Heard::Event(event) => Some(R::answer(event.clone()).expect("the stream's own")),
        _ => None,
    });
    said.collect()
}

/// Why the stream ended, once it has.
fn why(app: &TestApp<Probe>, of: CallId) -> Option<Option<wire::PairingError>> {
    let AllHeard(heard) = app.screen();
    heard.iter().find_map(|(call, heard)| match heard {
        Heard::Ended(why) if *call == of => Some(why.as_ref().map(|why| match why {
            Failure::Refused(error) => error.detail().expect("a pairing's reason"),
            other => panic!("it was refused: {other:?}"),
        })),
        _ => None,
    })
}

fn ended_because(app: &TestApp<Probe>, of: CallId) -> Reason {
    let why = why(app, of).expect("it ended").expect("with why");
    why.reason()
}

impl Two {
    fn asks_the_studio(&mut self) -> CallId {
        self.asks(self.studio)
    }

    fn asks(&mut self, far: Machine) -> CallId {
        let host_id = far.host_id();
        let of = wire::ask_to_pair_request::Of::HostId(host_id);
        let request = wire::AskToPairRequest { of: Some(of) };
        let call = opens(&mut self.here, own(self.laptop), request);
        self.w.settle();
        call
    }

    /// What the laptop's person compares.
    fn compares(&self, call: CallId) -> wire::PairCompare {
        match said::<wire::AskToPairRequest>(&self.here, call).pop() {
            Some(wire::AskToPairResponse {
                news: Some(AskNews::Compare(compare)),
            }) => compare,
            other => panic!("there is a number to compare: {other:?}"),
        }
    }

    /// The asks waiting at the studio now.
    fn waiting(&mut self) -> Vec<wire::WaitingAsk> {
        let request = wire::SubscribeAsksRequest::default();
        let call = opens(&mut self.there, Address::Installation, request);
        self.w.settle();
        let last = said::<wire::SubscribeAsksRequest>(&self.there, call).pop();
        last.expect("what waits is said at once").asks
    }

    fn says(&mut self, at: Machine, token: Vec<u8>, yes: bool) -> Result<(), Failure> {
        use wire::answer_ask_request::Answer;
        let answer = match yes {
            true => Answer::Pair(wire::PairYes::default()),
            false => Answer::No(wire::PairNo::default()),
        };
        let request = wire::AnswerAskRequest {
            profile_id: at.profile(),
            token,
            answer: Some(answer),
        };
        let app = match at.host_id() == self.laptop.host_id() {
            true => &mut self.here,
            false => &mut self.there,
        };
        ask(&mut self.w, app, Address::Installation, request).map(drop)
    }

    /// The laptop's person says the numbers match, which is answered once
    /// the other's does.
    fn says_yes_here(&mut self, token: Vec<u8>) {
        let yes = wire::PairYes::default();
        let request = wire::AnswerAskRequest {
            profile_id: self.laptop.profile(),
            token,
            answer: Some(wire::answer_ask_request::Answer::Pair(yes)),
        };
        let to = Address::Installation;
        self.here.press_stale(Do::Ask(to, request.request()));
        self.w.settle();
    }

    fn peers(&mut self) -> [Vec<String>; 2] {
        let w = &mut self.w;
        [
            (&mut self.here, self.laptop),
            (&mut self.there, self.studio),
        ]
        .map(|(app, on)| {
            let peers = ask(w, app, own(on), wire::ListPeersRequest {})
                .unwrap()
                .peers;
            peers.into_iter().map(|peer| peer.name).collect()
        })
    }
}

#[test]
fn two_that_say_the_numbers_match_are_paired_and_connected() {
    let mut two = two(1);
    let asking = two.asks_the_studio();
    let compare = two.compares(asking);
    assert_eq!(compare.peer.unwrap().name, "studio");
    let [waiting] = two.waiting().try_into().expect("one ask waits");
    assert_eq!(Some(waiting.number), compare.number);
    assert_eq!(waiting.peer.unwrap().name, "laptop");

    two.says_yes_here(compare.token);
    assert_eq!(
        two.peers(),
        [Vec::<String>::new(), Vec::new()],
        "one yes is not two"
    );
    two.says(two.studio, waiting.token, true).unwrap();

    let last = said::<wire::AskToPairRequest>(&two.here, asking)
        .pop()
        .unwrap();
    assert!(matches!(last.news, Some(AskNews::Paired(peer)) if peer.name == "studio"));
    assert_eq!(why(&two.here, asking), Some(None));
    assert_eq!(two.peers(), [["studio".to_owned()], ["laptop".to_owned()]]);
    assert!(two.waiting().is_empty());
}

#[test]
fn a_no_ends_it_on_both_sides_and_the_next_ask_waits_a_while() {
    let mut two = two(2);
    let asking = two.asks_the_studio();
    let token = two.waiting()[0].token.clone();
    two.says(two.studio, token, false).unwrap();
    assert_eq!(ended_because(&two.here, asking), Reason::Declined);
    assert!(two.waiting().is_empty());

    let again = two.asks_the_studio();
    assert!(said::<wire::AskToPairRequest>(&two.here, again).is_empty());
    two.w.advance(11 * SEC);
    two.compares(again);
}

#[test]
fn an_ask_let_go_is_withdrawn_where_it_was_put() {
    let mut two = two(3);
    let asking = two.asks_the_studio();
    assert_eq!(two.waiting().len(), 1);
    two.here.press_stale(Do::Stop(asking));
    two.w.settle();
    assert!(two.waiting().is_empty());
}

#[test]
fn a_connection_that_breaks_ends_the_ask_on_both_sides() {
    let mut two = two(4);
    let asking = two.asks_the_studio();
    two.w.cut(two.laptop, two.studio);
    assert_eq!(ended_because(&two.here, asking), Reason::Unreachable);
    assert!(two.waiting().is_empty());
}

#[test]
fn a_device_that_is_not_there_is_dialled_for_a_while_and_given_up() {
    let mut two = two(5);
    two.w.cut(two.laptop, two.studio);
    let asking = two.asks_the_studio();
    assert_eq!(why(&two.here, asking), None);
    two.w.advance(60 * SEC);
    assert_eq!(ended_because(&two.here, asking), Reason::Unreachable);
}

#[test]
fn who_holds_an_invitations_link_pairs_with_one_yes() {
    let mut two = two(6);
    let inviting = opens(
        &mut two.there,
        own(two.studio),
        wire::InviteRequest::default(),
    );
    two.w.settle();
    let shown = |two: &Two| said::<wire::InviteRequest>(&two.there, inviting).pop();
    let Some(InviteNews::Open(open)) = shown(&two).and_then(|said| said.news) else {
        panic!("a code is shown");
    };
    let of = Some(wire::ask_to_pair_request::Of::Link(open.link));
    let request = wire::AskToPairRequest { of };
    let asking = opens(&mut two.here, own(two.laptop), request);
    two.w.settle();
    let joining = shown(&two).and_then(|said| said.news);
    assert!(matches!(joining, Some(InviteNews::Joining(peer)) if peer.name == "laptop"));
    let compare = two.compares(asking);
    assert_eq!(compare.number, None);
    two.says(two.laptop, compare.token, true).unwrap();
    let paired = shown(&two).and_then(|said| said.news);
    assert!(matches!(paired, Some(InviteNews::Paired(peer)) if peer.name == "laptop"));
    assert_eq!(two.peers(), [["studio".to_owned()], ["laptop".to_owned()]]);
}

#[test]
fn an_ask_to_any_profile_waits_and_is_answered_there() {
    let mut two = two(9);
    let work = two.studio.add_profile("work");
    let asking = two.asks(work);
    let [waiting] = two.waiting().try_into().expect("one ask waits");
    assert_eq!(waiting.profile_id, work.profile());
    let token = two.compares(asking).token;
    two.says_yes_here(token);
    two.says(work, waiting.token, true).unwrap();
    let last = said::<wire::AskToPairRequest>(&two.here, asking).pop();
    assert!(matches!(last.unwrap().news, Some(AskNews::Paired(_))));
    let request = wire::ListPeersRequest {};
    let peers = ask(&mut two.w, &mut two.there, own(two.studio), request).unwrap();
    assert!(peers.peers.is_empty(), "the other profile trusts nobody");
}

#[test]
fn an_unpaired_device_learns_it_is_trusted_no_more() {
    let mut two = two(7);
    two.w.pair(two.laptop, two.studio);
    let fleet = opens(
        &mut two.there,
        own(two.studio),
        wire::SubscribeInventoryRequest::default(),
    );
    two.w.settle();
    let unpair = wire::UnpairRequest {
        host_id: two.studio.host_id(),
        others_too: false,
    };
    let left = ask(&mut two.w, &mut two.here, own(two.laptop), unpair).unwrap();
    assert_eq!(left.peer.unwrap().name, "studio");
    two.w.advance(60 * SEC);
    let revoked = said::<wire::SubscribeInventoryRequest>(&two.there, fleet)
        .into_iter()
        .filter_map(|said| match said.event?.of? {
            wire::inventory_event::Of::Host(host) => Some(host),
            _ => None,
        })
        .filter(|host| host.host_id() == two.laptop.host_id())
        .filter_map(|host| host.trusted()?.reach.clone())
        .any(|reach| matches!(reach, wire::trusted::Reach::Offline(off) if off.revoked));
    assert!(revoked, "the studio says the laptop unpaired it");
    assert_eq!(two.peers(), [vec![], vec!["laptop".to_owned()]]);
}

#[test]
fn a_machine_is_added_over_ssh_once_it_took_the_password() {
    let mut w = World::new(8);
    let laptop = w.machine("laptop");
    let server = w.machine("server");
    w.reaches_over_ssh(
        laptop,
        server,
        &[("person@server's password: ", "open sesame")],
    );
    let mut app = w.attach::<Probe>(laptop);
    let machines = ask(
        &mut w,
        &mut app,
        own(laptop),
        wire::ListSshMachinesRequest {},
    )
    .unwrap();
    assert_eq!(machines.machines[0].target, "server");

    let saying = |of| wire::AddOverSshRequest { of: Some(of) };
    let adds = |app: &mut TestApp<Probe>, w: &mut World, password: &str| {
        let add = wire::AddMachine {
            target: "server".to_owned(),
            ..wire::AddMachine::default()
        };
        let add = saying(wire::add_over_ssh_request::Of::Add(add));
        let call = opens(app, own(laptop), add);
        w.settle();
        let reply = saying(wire::add_over_ssh_request::Of::Reply(password.to_owned()));
        app.press_stale(Do::Write(call, reply.request()));
        w.settle();
        let last = said::<wire::AddOverSshRequest>(app, call).pop();
        last.unwrap().news.unwrap()
    };
    use wire::add_over_ssh_response::News;
    assert!(matches!(adds(&mut app, &mut w, "wrong"), News::Failed(_)));
    let added = adds(&mut app, &mut w, "open sesame");
    let News::Added(added) = added else {
        panic!("it is added: {added:?}");
    };
    assert_eq!(added.peer.unwrap().name, "server");
    let peers = ask(&mut w, &mut app, own(laptop), wire::ListPeersRequest {}).unwrap();
    assert_eq!(peers.peers[0].name, "server");
    let machines = ask(
        &mut w,
        &mut app,
        own(laptop),
        wire::ListSshMachinesRequest {},
    )
    .unwrap();
    assert!(machines.machines.is_empty(), "it is paired now");
}
