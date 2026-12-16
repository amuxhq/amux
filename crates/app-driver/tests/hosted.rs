//! What a driver carries for an app that hosts its installation: the
//! switches the installation reads, and the account service's calls, made
//! with the profile's own sign-in rather than one the platform borrows.

use std::sync::{Arc, Mutex, mpsc};

use app_core::accounts::{AccountNews, DeletionWent};
use app_core::kit::{
    BillingInterval, CloudCall, CloudWent, Effect, HostNews, Input, OfferRole, Output, PaywallFrom,
    ProfileId, PushDevice, PushTransport, UsageEvent,
};
use app_driver::{AccountCall, Hosted, Session};
use futures_util::future::BoxFuture;
use wire::ByteKey;

use crate::daemon::{Outside, PROFILE};

/// An installation and account service that keep what they were told.
#[derive(Default)]
struct Told {
    said: Mutex<Vec<String>>,
    /// The profiles signed in, with their sessions.
    signed_in: Mutex<Vec<(ProfileId, Session)>>,
    /// Each session ended, as its ending runs.
    ended: Mutex<Option<mpsc::Sender<Session>>>,
}

impl Told {
    fn said(&self) -> Vec<String> {
        self.said.lock().unwrap().clone()
    }

    fn say(&self, what: String) {
        self.said.lock().unwrap().push(what);
    }
}

impl Hosted for Told {
    fn sharing(&self, telemetry: bool, auto_reports: bool) {
        self.say(format!("sharing {telemetry} {auto_reports}"));
    }

    fn want_notifications(&self, _: &ProfileId, key: Option<Vec<u8>>) {
        self.say(format!("want notifications {key:?}"));
    }

    fn session(&self, profile: &ProfileId) -> Option<Session> {
        let signed_in = self.signed_in.lock().unwrap();
        let session = signed_in.iter().find(|(one, _)| one == profile);
        session.map(|(_, session)| session.clone())
    }

    fn account(&self, session: Session, call: AccountCall) -> BoxFuture<'static, CloudWent> {
        self.say(format!("{call:?} as {}", session.token));
        Box::pin(async { CloudWent::Done })
    }

    fn delete_account(&self, session: Session, email: String) -> BoxFuture<'static, DeletionWent> {
        self.say(format!("delete {email} as {}", session.token));
        Box::pin(async { DeletionWent::Deleted })
    }

    fn end_session(&self, session: Session) -> BoxFuture<'static, ()> {
        let ended = self.ended.lock().unwrap().clone();
        Box::pin(async move {
            if let Some(ended) = ended {
                let _ = ended.send(session);
            }
        })
    }

    fn refresh_entitlement(&self, _: &ProfileId) -> BoxFuture<'static, CloudWent> {
        self.say("refresh".to_owned());
        Box::pin(async { CloudWent::Done })
    }

    fn record(&self, profile: Option<&ProfileId>, event: UsageEvent) {
        self.say(format!("record {:?} {event:?}", profile.is_some()));
    }
}

fn signed_in() -> Arc<Told> {
    let told = Arc::new(Told::default());
    let session = Session {
        service: "https://amux.sh".to_owned(),
        token: "token-a".to_owned(),
    };
    told.signed_in
        .lock()
        .unwrap()
        .push((PROFILE.to_vec(), session));
    told
}

fn effect(effect: Effect) -> Output {
    Output::Effect(effect)
}

#[test]
fn the_switches_reach_the_installation_as_they_change() {
    let told = signed_in();
    let outside = Outside::hosting(told.clone());
    outside.carry(effect(Effect::Sharing {
        telemetry: false,
        auto_reports: true,
    }));
    assert_eq!(told.said(), ["sharing false true"]);
}

#[test]
fn deleting_an_account_is_asked_as_its_profile_and_heard_by_the_core() {
    let told = signed_in();
    let mut outside = Outside::hosting(told.clone());
    outside.carry(effect(Effect::DeleteAccount {
        profile: ByteKey(PROFILE.to_vec()),
        email: "ada@example.com".to_owned(),
    }));
    assert_eq!(
        outside.came(),
        Input::Host(HostNews::Account(AccountNews::Deletion(
            DeletionWent::Deleted
        )))
    );
    assert_eq!(told.said(), ["delete ada@example.com as token-a"]);
}

#[test]
fn an_account_signed_in_nowhere_is_not_asked_for() {
    let told = Arc::new(Told::default());
    let mut outside = Outside::hosting(told.clone());
    outside.carry(effect(Effect::DeleteAccount {
        profile: ByteKey(PROFILE.to_vec()),
        email: "ada@example.com".to_owned(),
    }));
    let unknown = HostNews::Account(AccountNews::Deletion(DeletionWent::Unrecognised));
    assert_eq!(outside.came(), Input::Host(unknown));
    let device = PushDevice {
        transport: PushTransport::Fcm,
        sandbox: false,
        token: "push".to_owned(),
    };
    outside.carry(effect(Effect::RegisterDevice {
        profile: PROFILE.to_vec(),
        host: b"host".to_vec(),
        device,
    }));
    let call = CloudCall::RegisterDevice(PROFILE.to_vec());
    let went = CloudWent::SignedOut;
    assert_eq!(outside.came(), Input::Host(HostNews::Cloud { call, went }));
    assert!(told.said().is_empty());
}

#[test]
fn a_session_nothing_keeps_is_ended_at_its_service() {
    let told = signed_in();
    let (ended, ending) = mpsc::channel();
    *told.ended.lock().unwrap() = Some(ended);
    let outside = Outside::hosting(told);
    outside.carry(effect(Effect::EndSession {
        service: "https://amux.sh".to_owned(),
        session_token: "token-b".to_owned(),
    }));
    let session = Session {
        service: "https://amux.sh".to_owned(),
        token: "token-b".to_owned(),
    };
    assert_eq!(ending.recv_timeout(patience::PATIENCE), Ok(session));
}

#[test]
fn what_only_the_platform_does_goes_to_it() {
    let outside = Outside::hosting(signed_in());
    let share = Effect::ShareText("https://amux.sh/get".to_owned());
    assert_eq!(outside.driver.carry(effect(share.clone())), Some(share));
}

#[test]
fn usage_events_reach_the_hosted_installation_and_never_the_platform() {
    let told = signed_in();
    let outside = Outside::hosting(told.clone());
    for (profile, event) in [
        (
            Some(PROFILE.to_vec()),
            UsageEvent::PaywallViewed {
                from: PaywallFrom::Hosts,
            },
        ),
        (
            Some(PROFILE.to_vec()),
            UsageEvent::PurchaseStarted {
                interval: BillingInterval::Yearly,
            },
        ),
        (
            None,
            UsageEvent::SignInOfferShown {
                role: OfferRole::Receiver,
            },
        ),
    ] {
        assert_eq!(
            outside.driver.carry(Output::Record { profile, event }),
            None
        );
    }
    assert_eq!(
        told.said(),
        [
            "record true PaywallViewed { from: Hosts }",
            "record true PurchaseStarted { interval: Yearly }",
            "record false SignInOfferShown { role: Receiver }",
        ]
    );
}
