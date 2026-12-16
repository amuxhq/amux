//! What the phone's driver carries beside the daemon's calls, done by the
//! installation the phone hosts and by the account service as that
//! installation's profiles are signed in to it.

use std::sync::{Arc, Weak};

use app_core::accounts::{DeletionWent, Seller};
use app_core::kit::{CloudWent, ProfileId, PushDevice, SignedPurchase, UsageEvent};
use app_driver::{AccountCall, Hosted, Session};
use app_embedded::EmbeddedRuntime;
use app_values::{
    AccountFailure, AccountReply, AccountRequest, BillingInterval, DeletionAnswer, OfferRole,
    PaywallFrom, PurchaseSource, PushEnvironment, PushRegistration, PushTransport, StorePurchase,
};
use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;

use crate::account;

/// Holds the installation weakly: stopping the phone shuts it down, which
/// takes the last strong hold on it.
pub(crate) struct Installed(pub(crate) Weak<EmbeddedRuntime>);

impl Installed {
    fn embedded(&self) -> Option<Arc<EmbeddedRuntime>> {
        self.0.upgrade()
    }
}

fn profile_id(profile: &ProfileId) -> Option<node::ProfileId> {
    node::ProfileId::from_slice(profile).ok()
}

impl Hosted for Installed {
    fn sharing(&self, telemetry: bool, auto_reports: bool) {
        if let Some(embedded) = self.embedded() {
            embedded.set_telemetry(telemetry);
            embedded.set_auto_reports(auto_reports);
        }
    }

    fn want_notifications(&self, profile: &ProfileId, key: Option<Vec<u8>>) {
        if let (Some(embedded), Some(profile)) = (self.embedded(), profile_id(profile)) {
            // A profile removed meanwhile has nobody left to notify.
            let _ = embedded.want_notifications(profile, key);
        }
    }

    fn session(&self, profile: &ProfileId) -> Option<Session> {
        let (service, token) = self.embedded()?.account_session(profile_id(profile)?)?;
        Some(Session { service, token })
    }

    fn account(&self, session: Session, call: AccountCall) -> BoxFuture<'static, CloudWent> {
        let Session {
            service: cloud,
            token,
        } = session;
        let request = match call {
            AccountCall::RegisterDevice { host, device } => {
                let Some(host) = host_name(&host) else {
                    return std::future::ready(CloudWent::Refused("no such device".into())).boxed();
                };
                AccountRequest::RegisterDevice {
                    cloud,
                    token,
                    host,
                    device: registration(device),
                }
            }
            AccountCall::RemoveDevice { host } => {
                let Some(host) = host_name(&host) else {
                    return std::future::ready(CloudWent::Done).boxed();
                };
                AccountRequest::RemoveDevice { cloud, token, host }
            }
            AccountCall::RecordPurchase(purchase) => AccountRequest::RecordPurchase {
                cloud,
                token,
                purchase: store_purchase(purchase),
            },
        };
        async move {
            match account::reply(request).await {
                AccountReply::Failed(AccountFailure::Unauthenticated) => CloudWent::SignedOut,
                AccountReply::Failed(AccountFailure::Timeout) => {
                    CloudWent::Unreached(words(AccountFailure::Timeout))
                }
                AccountReply::Failed(AccountFailure::Network { message }) => {
                    CloudWent::Unreached(message)
                }
                AccountReply::Failed(failure) => CloudWent::Refused(words(failure)),
                _ => CloudWent::Done,
            }
        }
        .boxed()
    }

    fn delete_account(&self, session: Session, email: String) -> BoxFuture<'static, DeletionWent> {
        let request = AccountRequest::DeleteAccount {
            cloud: session.service,
            token: session.token,
            typed_address: email,
        };
        async move {
            match account::reply(request).await {
                AccountReply::Deletion(DeletionAnswer::Deleted) => DeletionWent::Deleted,
                AccountReply::Deletion(DeletionAnswer::Blocked { source, manage_url }) => {
                    DeletionWent::Renews {
                        at: seller(source),
                        url: manage_url,
                    }
                }
                AccountReply::Failed(AccountFailure::Unauthenticated) => DeletionWent::Unrecognised,
                AccountReply::Failed(AccountFailure::Timeout | AccountFailure::Network { .. }) => {
                    DeletionWent::Lost
                }
                AccountReply::Failed(failure) => DeletionWent::Refused(words(failure)),
                _ => DeletionWent::Refused(words(AccountFailure::Unreadable)),
            }
        }
        .boxed()
    }

    fn end_session(&self, session: Session) -> BoxFuture<'static, ()> {
        let request = AccountRequest::SignOut {
            cloud: session.service,
            token: session.token,
        };
        account::reply(request).map(drop).boxed()
    }

    fn refresh_entitlement(&self, profile: &ProfileId) -> BoxFuture<'static, CloudWent> {
        let (Some(embedded), Some(profile)) = (self.embedded(), profile_id(profile)) else {
            return std::future::ready(CloudWent::SignedOut).boxed();
        };
        embedded
            .refresh_entitlement(profile)
            .map(|went| match went {
                Ok(()) => CloudWent::Done,
                Err(error) => CloudWent::Unreached(error.to_string()),
            })
            .boxed()
    }

    fn record(&self, profile: Option<&ProfileId>, event: UsageEvent) {
        if let Some(embedded) = self.embedded() {
            embedded.record(profile.and_then(profile_id), usage_event(event));
        }
    }
}

/// A host as the account service's device routes name it.
fn host_name(host: &[u8]) -> Option<String> {
    Some(node::HostId::from_slice(host).ok()?.to_string())
}

fn registration(device: PushDevice) -> PushRegistration {
    PushRegistration {
        transport: match device.transport {
            app_core::kit::PushTransport::Apns => PushTransport::Apns,
            app_core::kit::PushTransport::Fcm => PushTransport::Fcm,
        },
        environment: if device.sandbox {
            PushEnvironment::Sandbox
        } else {
            PushEnvironment::Production
        },
        token: device.token,
    }
}

fn store_purchase(purchase: SignedPurchase) -> StorePurchase {
    match purchase.store {
        Seller::GooglePlay => StorePurchase::PlayStore {
            purchase_token: purchase.signed,
            product_id: purchase.product,
        },
        Seller::AppStore | Seller::Web => StorePurchase::AppStore {
            signed_transaction: purchase.signed,
        },
    }
}

fn seller(source: PurchaseSource) -> Seller {
    match source {
        PurchaseSource::AppStore => Seller::AppStore,
        PurchaseSource::PlayStore => Seller::GooglePlay,
        PurchaseSource::Web => Seller::Web,
    }
}

fn usage_event(event: UsageEvent) -> app_values::UsageEvent {
    match event {
        UsageEvent::PaywallViewed { from } => app_values::UsageEvent::PaywallViewed {
            from: match from {
                app_core::kit::PaywallFrom::Agents => PaywallFrom::Agents,
                app_core::kit::PaywallFrom::Hosts => PaywallFrom::Hosts,
                app_core::kit::PaywallFrom::You => PaywallFrom::You,
            },
        },
        UsageEvent::PurchaseStarted { interval } => app_values::UsageEvent::PurchaseStarted {
            interval: match interval {
                app_core::kit::BillingInterval::Monthly => BillingInterval::Monthly,
                app_core::kit::BillingInterval::Yearly => BillingInterval::Yearly,
            },
        },
        UsageEvent::SignInOfferShown { role } => app_values::UsageEvent::SignInOfferShown {
            role: match role {
                app_core::kit::OfferRole::Offerer => OfferRole::Offerer,
                app_core::kit::OfferRole::Receiver => OfferRole::Receiver,
            },
        },
    }
}

/// How a failed call reads to the person who asked for it.
fn words(failure: AccountFailure) -> String {
    match failure {
        AccountFailure::Unauthenticated => "amux.sh no longer takes this sign-in.".into(),
        AccountFailure::Timeout => "amux.sh did not answer in time.".into(),
        AccountFailure::Network { message } => message,
        AccountFailure::NoSubscription => "This account has no subscription.".into(),
        AccountFailure::NotThisAccount => "That is not this account's address.".into(),
        AccountFailure::OtherSignIn | AccountFailure::NoSignIn => {
            "The sign-in did not finish.".into()
        }
        AccountFailure::Unreadable => "amux.sh answered in a way this version cannot read.".into(),
        AccountFailure::Refused { reason } => reason.unwrap_or_else(|| "amux.sh refused.".into()),
    }
}
