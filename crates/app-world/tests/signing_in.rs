//! Signing a device in to an account, and offering that account to another.

use app_core::kit::calls::Carried;
use app_core::kit::{Address, CallId, Failure};
use app_test::TestApp;
use app_world::{Machine, World};
use wire::cloud_standing::Standing;
use wire::sign_in_event::Of;

use crate::agents::refused;
use crate::probe::{Heard, Probe, ask, ended, events, follow};

const TOP: Address = Address::Installation;
const ADA: &str = "ada@example.com";

struct Desk {
    w: World,
    desk: Machine,
    app: TestApp<Probe>,
}

fn desk() -> Desk {
    let mut w = World::new(1);
    let desk = w.machine("desk");
    let app = w.attach::<Probe>(desk);
    Desk { w, desk, app }
}

impl Desk {
    fn ask<R: Carried>(&mut self, request: R) -> Result<R::Answer, Failure> {
        ask(&mut self.w, &mut self.app, TOP, request)
    }

    /// Starts signing in, on the profile named or whichever it finds.
    fn sign_in(&mut self, profile: Option<Vec<u8>>) -> CallId {
        let request = wire::SignInRequest {
            profile_id: profile,
            ..wire::SignInRequest::default()
        };
        let call = follow(&mut self.w, &mut self.app, TOP, request);
        assert!(matches!(self.said(call)[..], [Of::Code(_)]));
        call
    }

    fn said(&self, sign_in: CallId) -> Vec<Of> {
        let said = events::<wire::SignInRequest>(&self.app, sign_in);
        said.into_iter()
            .map(|said| said.event.unwrap().of.unwrap())
            .collect()
    }
}

fn standing(machine: Machine) -> Standing {
    let mut profiles = machine.profiles().into_iter();
    let own = profiles.find(|profile| profile.id == machine.profile());
    own.unwrap().cloud.unwrap().standing.unwrap()
}

fn connected_as(machine: Machine) -> Option<wire::Tier> {
    use wire::relay_link::State;
    match standing(machine) {
        Standing::SignedIn(wire::RelayLink {
            state: Some(State::Connected(connected)),
        }) => Some(connected.tier()),
        _ => None,
    }
}

#[test]
fn a_code_approved_signs_the_device_in_and_signing_out_ends_it() {
    let mut t = desk();
    t.w.at_account(ADA, |account| account.pays = true);
    let sign_in = t.sign_in(None);
    assert_eq!(t.desk.signed_in_as(), None);
    t.w.approve_sign_in(ADA);
    let said = t.said(sign_in);
    let Some(Of::SignedIn(profile)) = said.last() else {
        panic!("{said:?}");
    };
    assert_eq!(profile.email, ADA);
    assert_eq!(t.desk.signed_in_as().as_deref(), Some(ADA));
    assert_eq!(connected_as(t.desk), Some(wire::Tier::Pro));

    let link = wire::WebSignInLinkRequest {
        profile_id: t.desk.profile(),
        path: "/offer".to_owned(),
    };
    assert!(t.ask(link).unwrap().url.contains(ADA));

    let here = Address::Profile(t.desk.profile());
    ask(&mut t.w, &mut t.app, here, wire::SignOutRequest {}).unwrap();
    assert_eq!(t.desk.signed_in_as(), None);
    assert!(matches!(standing(t.desk), Standing::SignedOut(_)));
}

#[test]
fn a_sign_in_turned_down_or_out_of_reach_says_so() {
    let mut t = desk();
    let sign_in = t.sign_in(None);
    t.w.refuse_sign_in();
    let Some(Heard::Ended(Some(Failure::Refused(error)))) = ended(&t.app, sign_in) else {
        panic!("the sign-in is over");
    };
    assert_eq!(error.code(), wire::ErrorCode::Unauthenticated);

    t.w.account_service_is_down(true);
    let request = wire::SignInRequest::default();
    let down = follow(&mut t.w, &mut t.app, TOP, request);
    assert_eq!(t.said(down), []);
    assert!(matches!(ended(&t.app, down), Some(Heard::Ended(Some(_)))));
}

#[test]
fn a_profile_that_holds_agents_is_asked_about_before_an_account_takes_it() {
    let mut t = desk();
    t.desk.agent("fix-login");
    let sign_in = t.sign_in(Some(t.desk.profile()));
    t.w.approve_sign_in(ADA);
    let said = t.said(sign_in);
    let Some(Of::Adopt(question)) = said.last() else {
        panic!("{said:?}");
    };
    t.ask(wire::AnswerSignInRequest {
        sign_in_id: question.sign_in_id.clone(),
        adopt: true,
    })
    .unwrap();
    assert!(matches!(t.said(sign_in).last(), Some(Of::SignedIn(_))));
    assert_eq!(t.desk.signed_in_as().as_deref(), Some(ADA));
}

#[test]
fn a_second_account_gets_a_profile_of_its_own() {
    let mut t = desk();
    t.desk.sign_in(ADA);
    t.w.at_account("bob@example.com", |account| {
        account.name = Some("Bob".to_owned());
    });
    t.sign_in(None);
    t.w.approve_sign_in("bob@example.com");
    let labels = t.desk.profiles().into_iter().map(|profile| profile.label);
    assert_eq!(labels.collect::<Vec<_>>(), ["default", "Bob"]);
    assert_eq!(t.desk.signed_in_as().as_deref(), Some(ADA));
}

#[test]
fn a_session_the_service_ended_and_a_service_out_of_reach_tell_apart() {
    use wire::relay_link::State;
    let mut t = desk();
    t.desk.sign_in(ADA);
    let state = |desk| match standing(desk) {
        Standing::SignedIn(link) => link.state.unwrap(),
        other => panic!("{other:?}"),
    };
    t.w.account_service_is_down(true);
    assert!(matches!(state(t.desk), State::Retrying(_)));
    t.w.account_service_is_down(false);
    assert_eq!(connected_as(t.desk), Some(wire::Tier::Free));
    t.w.end_sign_ins(ADA);
    assert!(matches!(state(t.desk), State::SignInAgain(_)));
}

/// A phone signed in, and a computer it is paired with that is not.
struct Two {
    w: World,
    phone: Machine,
    desk: Machine,
    on_phone: TestApp<Probe>,
    on_desk: TestApp<Probe>,
    offers: CallId,
}

fn two() -> Two {
    let mut w = World::new(1);
    let (phone, desk) = (w.machine("phone"), w.machine("desk"));
    phone.sign_in(ADA);
    w.pair(phone, desk);
    let on_phone = w.attach::<Probe>(phone);
    let mut on_desk = w.attach::<Probe>(desk);
    let here = Address::Profile(desk.profile());
    let offers = wire::SubscribeSignInOffersRequest {};
    let offers = follow(&mut w, &mut on_desk, here, offers);
    Two {
        w,
        phone,
        desk,
        on_phone,
        on_desk,
        offers,
    }
}

impl Two {
    fn offer(&mut self) -> Result<wire::OfferSignInResponse, Failure> {
        let offer = wire::OfferSignInRequest {
            host_id: self.desk.host_id(),
        };
        let here = Address::Profile(self.phone.profile());
        ask(&mut self.w, &mut self.on_phone, here, offer)
    }

    fn answer(&mut self, accept: bool) -> Result<wire::AnswerSignInOfferResponse, Failure> {
        let answer = wire::AnswerSignInOfferRequest {
            host_id: self.phone.host_id(),
            accept,
        };
        let here = Address::Profile(self.desk.profile());
        ask(&mut self.w, &mut self.on_desk, here, answer)
    }

    /// Who offered the computer an account, as its app was last told.
    fn offered(&self) -> Vec<(String, String)> {
        let said = events::<wire::SubscribeSignInOffersRequest>(&self.on_desk, self.offers);
        let offers = said.into_iter().last().unwrap().offers.into_iter();
        offers.map(|offer| (offer.host_name, offer.email)).collect()
    }
}

#[test]
fn an_account_offered_to_a_paired_device_signs_it_in() {
    let mut two = two();
    assert_eq!(two.offered(), []);
    two.offer().unwrap();
    assert_eq!(two.offered(), [("phone".to_owned(), ADA.to_owned())]);
    let profile = two.answer(true).unwrap().profile.unwrap();
    assert_eq!(profile.email, ADA);
    assert_eq!(two.desk.signed_in_as().as_deref(), Some(ADA));
    assert_eq!(two.offered(), []);
}

#[test]
fn an_offer_made_while_the_devices_are_apart_arrives_once_they_are_not() {
    let mut two = two();
    two.w.cut(two.phone, two.desk);
    two.offer().unwrap();
    assert_eq!(two.offered(), []);
    two.w.mend(two.phone, two.desk);
    two.w.advance(60_000);
    assert_eq!(two.offered(), [("phone".to_owned(), ADA.to_owned())]);

    // Accepted with no way to the phone, it is there to accept again.
    two.w.cut(two.phone, two.desk);
    let error = refused(two.answer(true));
    assert_eq!(error.code(), wire::ErrorCode::Unavailable);
    assert_eq!(two.offered().len(), 1);
    two.answer(false).unwrap();
    assert_eq!(two.offered(), []);
}

#[test]
fn an_offer_goes_with_the_pairing() {
    let mut two = two();
    two.offer().unwrap();
    let here = Address::Profile(two.desk.profile());
    let unpair = wire::UnpairRequest {
        host_id: two.phone.host_id(),
        ..wire::UnpairRequest::default()
    };
    ask(&mut two.w, &mut two.on_desk, here, unpair).unwrap();
    assert_eq!(two.offered(), []);
}
