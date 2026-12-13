//! Pairing between whole daemons, as the people at them see it: one presses
//! Pair on the other's row and both compare a number, or one scans the code
//! the other shows. Each side's clients hear what is waiting and answer it
//! through the front door, and nothing is trusted before both sides agreed.
//!
//! Every host dials from 127.0.0.1, and a LAN listener admits ten new
//! handshakes a minute from one address, so no test here asks one host more
//! often than that.

use std::time::Duration;

use net_harness::pairing::{IGNORE, NO, Pairer, YES};
use net_harness::{Net, PATIENCE, Topology};
use node::harness::LiveRoute;
use support::*;
use wire::pairing_error::Reason;
use wire::{ask_to_pair_request, invite_response};

use crate::support;

/// Hosts that find each other on one network.
async fn nearby(names: &[&str]) -> Net {
    let topology = names.iter().fold(Topology::new(), |topology, name| {
        topology.host_decl(lan_host(name, "home"))
    });
    Net::start(topology).await.unwrap()
}

fn trusts(net: &Net, host: &str, other: &str) -> bool {
    edge(net, host).is_trusted(host_id(net, other))
}

/// The next set of asks a client shows that `wanted` takes.
async fn until_asks(
    asks: &mut tonic::Streaming<wire::SubscribeAsksResponse>,
    wanted: impl Fn(&[wire::WaitingAsk]) -> bool,
) -> Vec<wire::WaitingAsk> {
    tokio::time::timeout(PATIENCE, async {
        loop {
            let now = asks.message().await.unwrap().expect("the asks go on").asks;
            if wanted(&now) {
                return now;
            }
        }
    })
    .await
    .expect("the asks a client shows")
}

/// The laptop's person presses Pair on the desk's row: both screens show one
/// number, neither side trusts the other until both people said yes, and
/// then they are linked.
#[tokio::test(flavor = "multi_thread")]
async fn two_people_compare_a_number() {
    let net = nearby(&["desk", "laptop"]).await;
    let (mut laptop, mut desk) = (pairer(&net, "laptop").await, pairer(&net, "desk").await);

    let mut asking = laptop.ask(row_of(&net, "desk")).await.unwrap();
    let compare = asking.compare().await.unwrap();
    let waiting = desk.asked().await.unwrap();
    assert_eq!(compare.number, Some(waiting.number));
    assert!(waiting.number < 1_000_000);
    assert_eq!(waiting.profile_id, desk.profile.as_bytes());
    let peer = waiting.peer.clone().unwrap();
    assert_eq!(peer.host_id, host_id(&net, "laptop").as_bytes());
    assert_eq!(peer.name, "laptop");
    assert_eq!(peer.platform(), wire::Platform::here());
    assert!(!waiting.answered);

    // The desk's person alone said yes: the desk shows it is waiting for the
    // laptop's, and nothing is stored on either.
    let mut asks = desk.asks().await.unwrap();
    let mut answering = desk.clone();
    let token = waiting.token.clone();
    let desk_yes = tokio::spawn(async move { answering.answer(&token, YES).await });
    until_asks(&mut asks, |asks| {
        asks.first().is_some_and(|ask| ask.answered)
    })
    .await;
    assert!(!trusts(&net, "desk", "laptop") && !trusts(&net, "laptop", "desk"));

    laptop.answer(&compare.token, YES).await.unwrap();
    let paired = asking.paired().await.unwrap();
    assert_eq!(paired.host_id, host_id(&net, "desk").as_bytes());
    assert_eq!(paired.name, "desk");
    desk_yes.await.unwrap().unwrap();
    until_asks(&mut asks, <[_]>::is_empty).await;
    assert!(trusts(&net, "desk", "laptop") && trusts(&net, "laptop", "desk"));
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    println!(
        "both screens showed {:06}; paired after both yeses",
        waiting.number
    );
    net.shutdown().await.unwrap();
}

/// A no, and an ignored device, read the same at the other end, and the ask
/// after a no waits out the desk's rest by itself.
#[tokio::test(flavor = "multi_thread")]
async fn not_now_and_ignore_read_the_same_where_the_ask_came_from() {
    let net = nearby(&["desk", "laptop"]).await;
    let (mut laptop, mut desk) = (pairer(&net, "laptop").await, pairer(&net, "desk").await);
    let mut said = Vec::new();
    for answer in [NO, IGNORE] {
        let mut asking = laptop.ask(row_of(&net, "desk")).await.unwrap();
        asking.compare().await.unwrap();
        let waiting = desk.asked().await.unwrap();
        desk.answer(&waiting.token, answer).await.unwrap();
        let refused = asking.paired().await.unwrap_err();
        assert_eq!(why_unpaired(&refused), Reason::Declined);
        said.push(refused.message().to_owned());
        net.advance(Duration::from_millis(daemon_core::pairing::REST_MS))
            .unwrap();
    }
    // Ignored, the laptop asks nobody: the refusal is the desk's own.
    let mut asks = desk.asks().await.unwrap();
    let mut asking = laptop.ask(row_of(&net, "desk")).await.unwrap();
    let refused = asking.compare().await.unwrap_err();
    assert_eq!(why_unpaired(&refused), Reason::Declined);
    said.push(refused.message().to_owned());
    assert!(asks.message().await.unwrap().unwrap().asks.is_empty());
    assert!(said.iter().all(|words| *words == said[0]), "{said:?}");
    assert!(!trusts(&net, "desk", "laptop") && !trusts(&net, "laptop", "desk"));
    println!(
        "not now, ignore and an ignored device's ask all read {:?}",
        said[0]
    );
    net.shutdown().await.unwrap();
}

/// Every client of the desk shows the ask, whichever profile it is for, and
/// an answer in one takes it off the other.
#[tokio::test(flavor = "multi_thread")]
async fn every_client_shows_an_ask_and_one_answer_clears_it() {
    let net = nearby(&["desk", "laptop"]).await;
    let work = door(&net, "desk")
        .await
        .create_profile(wire::CreateProfileRequest {
            label: Some("work".to_owned()),
        })
        .await
        .unwrap()
        .into_inner()
        .profile
        .unwrap();
    let work = node::ProfileId::from_slice(&work.id).unwrap();
    let work_edge = net.profile_edge("desk", work).unwrap();
    let (mut laptop, mut desk) = (pairer(&net, "laptop").await, pairer(&net, "desk").await);
    // Two clients, both on the desk's first profile; the laptop asks for the
    // other one.
    let mut phone = net.front_door("desk").await.unwrap();
    let mut elsewhere = phone
        .subscribe_asks(wire::SubscribeAsksRequest {})
        .await
        .unwrap()
        .into_inner();
    let mut asking = laptop
        .ask(ask_to_pair_request::Of::Addr(
            work_edge.lan_addr().unwrap().to_string(),
        ))
        .await
        .unwrap();
    let compare = asking.compare().await.unwrap();
    let waiting = desk.asked().await.unwrap();
    assert_eq!(waiting.profile_id, work.as_bytes());
    let there = until_asks(&mut elsewhere, |asks| !asks.is_empty()).await;
    assert_eq!(there, vec![waiting.clone()]);

    let mut answering = Pairer {
        profile: work,
        ..desk.clone()
    };
    let (near, far) = tokio::join!(
        laptop.answer(&compare.token, YES),
        answering.answer(&waiting.token, YES)
    );
    near.unwrap();
    far.unwrap();
    until_asks(&mut elsewhere, <[_]>::is_empty).await;
    assert!(work_edge.is_trusted(host_id(&net, "laptop")));
    assert!(
        !trusts(&net, "desk", "laptop"),
        "the profile asked is the one that pairs"
    );
    // Answered, the ask is over for whoever presses next.
    let late = answering.answer(&waiting.token, NO).await.unwrap_err();
    assert_eq!(why_unpaired(&late), Reason::Withdrawn);
    println!("both clients showed the work profile's ask; one answer cleared it");
    net.shutdown().await.unwrap();
}

/// A client that goes away takes its ask, or its code, with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_goes_away_withdraws_its_ask_and_its_code() {
    let net = nearby(&["desk", "laptop"]).await;
    let (mut laptop, mut desk) = (pairer(&net, "laptop").await, pairer(&net, "desk").await);
    let mut asks = desk.asks().await.unwrap();
    let mut asking = laptop.ask(row_of(&net, "desk")).await.unwrap();
    asking.compare().await.unwrap();
    let waiting = until_asks(&mut asks, |asks| !asks.is_empty()).await;
    drop(asking);
    until_asks(&mut asks, <[_]>::is_empty).await;
    let late = desk.answer(&waiting[0].token, YES).await.unwrap_err();
    assert_eq!(why_unpaired(&late), Reason::Withdrawn);

    let shown = show_code(&net, "desk").await;
    let link = shown.link.clone();
    drop(shown);
    net_harness::until("the desk to put its code away", || async {
        match pairer(&net, "laptop").await.scan(&link).await {
            Err(status) if why_unpaired(&status) == Reason::BadInvitation => Ok(()),
            other => Err(format!("{other:?}")),
        }
    })
    .await
    .unwrap();
    assert!(!trusts(&net, "desk", "laptop"));
    println!("a dropped ask left the desk's screens; a dropped code pairs nobody");
    net.shutdown().await.unwrap();
}

/// A code pairs whoever scans it first, once: a scan broken off before its
/// person said yes leaves it good, the desk hears who is deciding and then
/// who paired, and the next device is told the code is used.
#[tokio::test(flavor = "multi_thread")]
async fn a_code_pairs_once_and_survives_a_scan_broken_off() {
    let net = nearby(&["desk", "laptop", "tablet"]).await;
    let mut shown = show_code(&net, "desk").await;
    assert!(
        shown.link.starts_with("https://amux.sh/p#"),
        "a signed-out desk's code is amux.sh's page: {}",
        shown.link
    );
    let mut laptop = pairer(&net, "laptop").await;
    let mut asking = laptop
        .ask(ask_to_pair_request::Of::Link(shown.link.clone()))
        .await
        .unwrap();
    let compare = asking.compare().await.unwrap();
    assert_eq!(compare.number, None, "a code needs no number");
    assert_eq!(compare.peer.unwrap().name, "desk");
    let joining = shown.next().await.unwrap();
    assert!(
        matches!(&joining, Some(invite_response::News::Joining(peer)) if peer.name == "laptop"),
        "{joining:?}"
    );
    assert!(
        !trusts(&net, "desk", "laptop"),
        "nobody at the laptop said yes"
    );
    drop(asking);

    laptop.scan(&shown.link).await.unwrap();
    let paired = shown.paired().await.unwrap();
    assert_eq!(paired.name, "laptop");
    assert_eq!(shown.next().await.unwrap(), None, "the code is used up");
    let second = pairer(&net, "tablet")
        .await
        .scan(&shown.link)
        .await
        .unwrap_err();
    assert_eq!(why_unpaired(&second), Reason::BadInvitation);
    assert!(!trusts(&net, "desk", "tablet"));
    println!("a broken-off scan, then one pairing; the tablet's scan: {second:?}");
    net.shutdown().await.unwrap();
}

/// A code dies with the daemon that showed it, and the next one it shows is
/// another.
#[tokio::test(flavor = "multi_thread")]
async fn a_code_dies_with_the_daemon_that_showed_it() {
    let mut net = nearby(&["desk", "laptop"]).await;
    let mut first = show_code(&net, "desk").await;
    net.kill_daemon("desk").await.unwrap();
    net.restart_daemon("desk").await.unwrap();
    first.paired().await.expect_err("the stream went with it");
    let second = show_code(&net, "desk").await;
    assert_ne!(first.link, second.link);
    let stale = net_harness::pairing::link_at(&first.link, edge(&net, "desk").lan_addr().unwrap());
    let mut laptop = pairer(&net, "laptop").await;
    let refused = laptop.scan(&stale).await.unwrap_err();
    assert_eq!(why_unpaired(&refused), Reason::BadInvitation);
    laptop.scan(&second.link).await.unwrap();
    assert!(trusts(&net, "laptop", "desk"));
    println!("the restarted desk refused its old code and paired by its new one");
    net.shutdown().await.unwrap();
}

/// Both people press Pair at once: one ask stands, and both screens show its
/// number.
#[tokio::test(flavor = "multi_thread")]
async fn both_press_pair_at_once() {
    let net = nearby(&["desk", "laptop"]).await;
    let (mut laptop, mut desk) = (pairer(&net, "laptop").await, pairer(&net, "desk").await);
    let press = async |person: &mut Pairer, row| {
        let mut asking = person.ask(row).await?;
        let compare = asking.compare().await?;
        Ok::<_, tonic::Status>((asking, compare))
    };
    let (near, far) = tokio::join!(
        press(&mut laptop, row_of(&net, "desk")),
        press(&mut desk, row_of(&net, "laptop"))
    );
    let ((mut near_ask, near), (mut far_ask, far)) = (near.unwrap(), far.unwrap());
    assert_eq!(near.number, far.number, "one number on both screens");
    let (a, b) = tokio::join!(
        laptop.answer(&near.token, YES),
        desk.answer(&far.token, YES)
    );
    a.unwrap();
    b.unwrap();
    near_ask.paired().await.unwrap();
    far_ask.paired().await.unwrap();
    assert!(trusts(&net, "desk", "laptop") && trusts(&net, "laptop", "desk"));
    println!("two presses, one number: {:?}", near.number);
    net.shutdown().await.unwrap();
}

/// A device cannot pair with itself: by its own code, or at its own address.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_does_not_pair_with_itself() {
    let net = nearby(&["desk"]).await;
    let shown = show_code(&net, "desk").await;
    let here = edge(&net, "desk").lan_addr().unwrap().to_string();
    for of in [
        row_of(&net, "desk"),
        ask_to_pair_request::Of::Link(shown.link.clone()),
        ask_to_pair_request::Of::Addr(here),
    ] {
        let mut asking = pairer(&net, "desk").await.ask(of.clone()).await.unwrap();
        let refused = asking.compare().await.unwrap_err();
        assert_eq!(why_unpaired(&refused), Reason::SelfPairing, "{of:?}");
    }
    assert!(edge(&net, "desk").trusted().is_empty());
    net.shutdown().await.unwrap();
}
