//! Who may reach the secrets a person saved: that person at this device, and
//! for letting this device in, at another of their own. Never an agent.

use futures_util::stream;
use tonic::{Code, Status};

use crate::host_acts::{EVERYONE, Setup, Who};

fn refused<T>(who: Who, call: &str, answer: Result<T, Status>, code: Code) -> String {
    let Err(refused) = answer else {
        panic!("{who:?} was answered {call}");
    };
    assert_eq!(refused.code(), code, "{who:?}, {call}: {refused:?}");
    refused.message().to_owned()
}

/// A person at this device alone. An agent here is refused every call, and
/// nothing of the service is on a link.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_person_at_this_device_looks_after_their_secrets() {
    let host = Setup::new().start().await;
    let mut secrets = host.secrets(Who::PersonHere);
    let said = secrets.subscribe_secrets(wire::SubscribeSecretsRequest {});
    let said = said.await.unwrap().into_inner().message().await.unwrap();
    assert_eq!(said.expect("what there is now").secrets, vec![]);

    for (who, code) in [
        (Who::AgentHere, Code::PermissionDenied),
        (Who::PersonThere, Code::Unimplemented),
        (Who::AgentThere, Code::Unimplemented),
    ] {
        let mut secrets = host.secrets(who);
        let read = secrets.subscribe_secrets(wire::SubscribeSecretsRequest {});
        refused(who, "subscribe", read.await, code);
        let save = secrets.save_secret(wire::SaveSecretRequest::default());
        refused(who, "save", save.await, code);
        let delete = secrets.delete_secret(wire::DeleteSecretRequest::default());
        refused(who, "delete", delete.await, code);
        let guard = secrets.guard_vaults(stream::pending());
        refused(who, "guard", guard.await, code);
    }
    host.stop().await;
}

/// Letting this device in is for a person at another device, and one of
/// their own: the paired host here is none, so it is refused too, for that
/// reason and no other.
#[tokio::test(flavor = "multi_thread")]
async fn no_agent_and_nobody_elses_device_hands_this_one_vaults() {
    let host = Setup::new().start().await;
    for who in EVERYONE {
        let taken = host.offers(who).take_vaults(stream::pending()).await;
        let why = refused(who, "take vaults", taken, Code::PermissionDenied);
        let own_devices = why.contains("only a person's own devices");
        assert_eq!(own_devices, who == Who::PersonThere, "{who:?}: {why}");
    }
    host.stop().await;
}
