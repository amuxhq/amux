//! What locks the person's secrets on a phone. An iPhone's is reached from
//! here; Android's only from its own side, which hands it over.

use std::sync::Arc;

use app_driver::{Chip, GuardFailed, Plain};
use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use wire::PersonShows;
use zeroize::Zeroizing;

/// What came of locking or opening.
#[derive(uniffi::Enum)]
pub enum LockWent {
    /// Each that was asked for, in order.
    Done(Vec<Vec<u8>>),
    /// The person thought better of it.
    SaidNo,
    /// Why not, in words for the person.
    Failed(String),
}

/// What the person shows the phone to have it opened, as it is set up now.
#[derive(uniffi::Enum)]
pub enum LockShown {
    Fingerprint,
    Face,
    /// Either: the phone doesn't say which.
    FingerprintOrFace,
    ScreenLock,
}

/// A key of the phone's own that is used only once the person showed that it
/// is them. Called where it may wait for them, and never on the main thread.
#[uniffi::export(with_foreign)]
pub trait SecretLock: Send + Sync {
    /// Whether the key that locked `locked` is still there. Nobody is asked.
    fn opens(&self, locked: Vec<u8>) -> bool;
    /// Nobody is asked for this either.
    fn shown(&self) -> LockShown;
    fn lock(&self, plain: Vec<u8>) -> LockWent;
    /// Opens each of `locked`, having asked the person whether they allow
    /// `why`. Not called `open`, which Swift keeps for itself.
    fn unlock(&self, locked: Vec<Vec<u8>>, why: String) -> LockWent;
}

/// The phone's lock, as the driver uses one.
pub struct Phones(pub Arc<dyn SecretLock>);

impl Phones {
    fn asks(
        &self,
        does: impl FnOnce(&dyn SecretLock) -> LockWent + Send + 'static,
    ) -> BoxFuture<'static, Result<Vec<Vec<u8>>, GuardFailed>> {
        let lock = self.0.clone();
        async move {
            match tokio::task::spawn_blocking(move || does(&*lock)).await {
                Ok(LockWent::Done(all)) => Ok(all),
                Ok(LockWent::SaidNo) => Err(GuardFailed::SaidNo),
                Ok(LockWent::Failed(why)) => Err(GuardFailed::Failed(why)),
                Err(gone) => Err(GuardFailed::Failed(gone.to_string())),
            }
        }
        .boxed()
    }
}

impl Chip for Phones {
    fn opens(&self, locked: &[u8]) -> bool {
        self.0.opens(locked.to_vec())
    }

    fn person_shows(&self) -> PersonShows {
        match self.0.shown() {
            LockShown::Fingerprint => PersonShows::Fingerprint,
            LockShown::Face => PersonShows::Face,
            LockShown::FingerprintOrFace => PersonShows::FingerprintOrFace,
            LockShown::ScreenLock => PersonShows::Unlocking,
        }
    }

    fn lock(&self, plain: Plain) -> BoxFuture<'static, Result<Vec<u8>, GuardFailed>> {
        let locked = self.asks(move |lock| lock.lock(plain.to_vec()));
        async move {
            let nothing = || GuardFailed::Failed("the phone locked nothing".to_owned());
            locked.await?.pop().ok_or_else(nothing)
        }
        .boxed()
    }

    fn open(
        &self,
        locked: Vec<Vec<u8>>,
        why: &str,
    ) -> BoxFuture<'static, Result<Vec<Plain>, GuardFailed>> {
        let why = why.to_owned();
        let opened = self.asks(move |lock| lock.unlock(locked, why));
        async move { Ok(opened.await?.into_iter().map(Zeroizing::new).collect()) }.boxed()
    }
}
