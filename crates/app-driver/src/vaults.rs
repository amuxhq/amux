//! The vaults this device can open, as its app keeps them: in a file, locked
//! by what only the device's own security chip opens, and only once the
//! person said yes.
//!
//! A vault opens every secret locked to it, so its private half is in the
//! clear only while it is being used, and is wiped after.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use app_core::kit::{LetInWent, ProfileId, Request, Response};
use app_core::secrets::Typed;
use client::secrets::{Guard, GuardFailed, Guarding, NotDone, Vault, VaultName};
use client::{Client, RpcError};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Bytes nobody but the person may have: wiped once let go of.
pub type Plain = Zeroizing<Vec<u8>>;

/// The device's security chip, as its system lets this app use it.
///
/// It is asked away from the thread that draws, so an answer may wait for the
/// person.
pub trait Chip: Send + Sync + 'static {
    /// Whether what it locked can still be opened, if the person says yes. It
    /// can't once the key it was locked with is gone. Nobody is asked.
    fn opens(&self, locked: &[u8]) -> bool;

    /// Locks `plain` so that only [`Chip::open`] on this device opens it. A
    /// device that needs the person for this asks them.
    fn lock(&self, plain: Plain) -> BoxFuture<'static, Result<Vec<u8>, GuardFailed>>;

    /// Opens each of `locked`, in order, having asked the person whether they
    /// allow `why`: once for all of them where the device can.
    fn open(
        &self,
        locked: Vec<Vec<u8>>,
        why: &str,
    ) -> BoxFuture<'static, Result<Vec<Plain>, GuardFailed>>;
}

/// How long a vault's name is, and its private half.
const HALF: usize = 32;

/// Vaults locked together, at one time.
#[derive(Clone, Serialize, Deserialize)]
struct Together {
    vaults: Vec<[u8; HALF]>,
    /// Each one's name and then its private half, in one lock.
    locked: Vec<u8>,
}

/// One profile's vaults.
pub(crate) struct Kept {
    chip: Arc<dyn Chip>,
    file: PathBuf,
    kept: Mutex<Vec<Together>>,
}

impl Kept {
    fn read(chip: Arc<dyn Chip>, file: PathBuf) -> Self {
        // One that doesn't read is one that opens nothing: this device is let
        // in again, as when it is new.
        let kept = std::fs::read(&file).ok();
        let kept = kept.and_then(|kept| serde_json::from_slice(&kept).ok());
        Self {
            chip,
            file,
            kept: Mutex::new(kept.unwrap_or_default()),
        }
    }

    /// Those whose lock still opens.
    fn working(&self) -> Vec<Together> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let works = |one: &&Together| self.chip.opens(&one.locked);
        kept.iter().filter(works).cloned().collect()
    }
}

fn failed(why: impl std::fmt::Display) -> GuardFailed {
    GuardFailed::Failed(why.to_string())
}

/// The vaults in what one lock held.
fn taken_out(plain: &Plain) -> Result<Vec<Vault>, GuardFailed> {
    let vault = |one: &[u8]| {
        let (name, half) = one.split_at(HALF);
        let mut private = Zeroizing::new([0; HALF]);
        private.copy_from_slice(half);
        Vault::from_private(VaultName::read(name).map_err(failed)?, private).map_err(failed)
    };
    plain.chunks_exact(HALF * 2).map(vault).collect()
}

impl Guard for Kept {
    fn vaults(&self) -> Vec<VaultName> {
        let mut vaults: Vec<VaultName> = Vec::new();
        for name in self.working().iter().flat_map(|one| &one.vaults) {
            if let Ok(name) = VaultName::read(name)
                && !vaults.contains(&name)
            {
                vaults.push(name);
            }
        }
        vaults
    }

    async fn open(&self, vaults: &[VaultName], why: &str) -> Result<Vec<Vault>, GuardFailed> {
        let mut left = vaults.to_vec();
        let mut locked = Vec::new();
        for one in self.working() {
            let has = |name: &VaultName| one.vaults.contains(name.as_bytes());
            if left.iter().any(has) {
                left.retain(|name| !has(name));
                locked.push(one.locked.clone());
            }
        }
        let mut opened = Vec::new();
        for plain in self.chip.open(locked, why).await? {
            opened.extend(taken_out(&plain)?);
        }
        opened.retain(|vault| vaults.contains(&vault.name()));
        Ok(opened)
    }

    async fn keep(&self, mut vaults: Vec<Vault>) -> Result<(), GuardFailed> {
        let had = self.vaults();
        vaults.retain(|vault| !had.contains(&vault.name()));
        if vaults.is_empty() {
            return Ok(());
        }
        // As long as it will be, so that no copy is left where it grew.
        let mut plain = Zeroizing::new(Vec::with_capacity(vaults.len() * HALF * 2));
        for vault in &vaults {
            plain.extend_from_slice(vault.name().as_bytes());
            plain.extend_from_slice(vault.private());
        }
        let names = vaults.iter().map(|vault| *vault.name().as_bytes());
        let names = names.collect();
        drop(vaults);
        let locked = self.chip.lock(plain).await?;
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let mut now = kept.clone();
        now.retain(|one| self.chip.opens(&one.locked));
        now.push(Together {
            vaults: names,
            locked,
        });
        let folder = self.file.parent().unwrap_or(Path::new(""));
        std::fs::create_dir_all(folder).map_err(failed)?;
        let written = serde_json::to_vec(&now).map_err(failed)?;
        os::fs::write_durably(&self.file, &written).map_err(failed)?;
        *kept = now;
        Ok(())
    }
}

/// One profile's vaults, and the daemon's knowing that this app guards them.
struct Held {
    kept: Arc<Kept>,
    guarding: Mutex<Option<Arc<Guarding<Kept>>>>,
}

/// What an app that can guard vaults does with them for its core.
pub(crate) struct Vaults {
    chip: Arc<dyn Chip>,
    folder: PathBuf,
    held: Mutex<HashMap<ProfileId, Arc<Held>>>,
}

/// Nobody guards once this is let go of, however that comes about.
struct Until<'a>(&'a Held);

impl Drop for Until<'_> {
    fn drop(&mut self) {
        self.0.says(None);
    }
}

impl Held {
    fn says(&self, guarding: Option<Arc<Guarding<Kept>>>) {
        *(self.guarding.lock()).unwrap_or_else(PoisonError::into_inner) = guarding;
    }

    fn guarding(&self) -> Option<Arc<Guarding<Kept>>> {
        let guarding = self.guarding.lock();
        guarding.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Vaults {
    pub(crate) fn new(chip: Arc<dyn Chip>, folder: PathBuf) -> Self {
        Self {
            chip,
            folder,
            held: Mutex::default(),
        }
    }

    fn of(&self, profile: &ProfileId) -> Arc<Held> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let held = held.entry(profile.clone()).or_insert_with(|| {
            let name: String = profile.iter().map(|byte| format!("{byte:02x}")).collect();
            let file = self.folder.join(format!("{name}.json"));
            Arc::new(Held {
                kept: Arc::new(Kept::read(self.chip.clone(), file)),
                guarding: Mutex::default(),
            })
        });
        held.clone()
    }

    /// Guards the profile's vaults on this device, `own`, until its daemon
    /// ends that.
    pub(crate) async fn guard(
        &self,
        client: &Client,
        profile: &ProfileId,
        own: &[u8],
    ) -> Result<(), NotDone> {
        let own = own.try_into().map_err(|_| NotDone::CannotOpen)?;
        let held = self.of(profile);
        let guarding = client.secrets().guard(own, held.kept.clone()).await?;
        let guarding = Arc::new(guarding);
        held.says(Some(guarding.clone()));
        let _until = Until(&held);
        guarding.ended().await;
        Ok(())
    }

    /// Lets the device `to` open what this one does.
    pub(crate) async fn let_in(
        &self,
        client: &Client,
        profile: &ProfileId,
        [own, to]: [&[u8]; 2],
        why: &str,
    ) -> LetInWent {
        let ids = own.try_into().ok().zip(to.try_into().ok());
        let Some((own, to)) = ids else {
            return LetInWent::Failed(NotDone::NotTaken.to_string());
        };
        let held = self.of(profile);
        match client.let_in(own, to, &*held.kept, why).await {
            Ok(()) => LetInWent::Done,
            Err(NotDone::Guard(GuardFailed::SaidNo)) => LetInWent::SaidNo,
            Err(why) => LetInWent::Failed(why.to_string()),
        }
    }

    /// Does what saving `request` takes that only this device's guard can:
    /// makes the vault a first secret is locked to, or, where the key is the
    /// one there was, locks that again. The answer, when that is all of it.
    pub(crate) async fn save(
        &self,
        client: &Client,
        profile: &ProfileId,
        request: &mut Request,
    ) -> Result<Option<Response>, NotDone> {
        let Request::SaveSecret(typed) = request else {
            return Ok(None);
        };
        let held = self.of(profile);
        if typed.key.is_none() {
            let answer = Response::SaveSecret(Box::default());
            return Self::say(client, &held, typed).await.map(|()| Some(answer));
        }
        if typed.vault.is_none() {
            let gone = || RpcError::Transport("amux isn’t ready yet. Try again.".to_owned());
            let guarding = held.guarding().ok_or_else(gone)?;
            let vault = guarding.vault_to_save_to().await?;
            typed.vault = Some(vault.as_bytes().to_vec());
        }
        Ok(None)
    }

    /// Says something else of a secret, which keeps its key.
    async fn say(client: &Client, held: &Held, typed: &Typed) -> Result<(), NotDone> {
        let secrets = client.secrets();
        let now = secrets.now().await?.secrets;
        let mut now = now.into_iter();
        let old = now.find(|one| Some(&one.id) == typed.replaces.as_ref());
        let old = old.ok_or(NotDone::CannotOpen)?;
        let said = crate::carry::said(typed);
        let changed = secrets.change(&*held.kept, &old, said, None, &typed.why);
        changed.await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use futures_util::FutureExt as _;

    use super::*;

    /// A chip whose lock is the bytes the other way round, behind the key it
    /// had then.
    #[derive(Default)]
    struct Pretend {
        key: AtomicU32,
        asked: AtomicU32,
        says_no: AtomicBool,
    }

    impl Pretend {
        fn asked(&self) -> u32 {
            self.asked.load(Ordering::SeqCst)
        }
    }

    impl Chip for Pretend {
        fn opens(&self, locked: &[u8]) -> bool {
            locked.starts_with(&self.key.load(Ordering::SeqCst).to_be_bytes())
        }

        fn lock(&self, plain: Plain) -> BoxFuture<'static, Result<Vec<u8>, GuardFailed>> {
            let key = self.key.load(Ordering::SeqCst).to_be_bytes();
            let locked = plain.iter().rev().copied();
            let locked = key.into_iter().chain(locked).collect();
            async { Ok(locked) }.boxed()
        }

        fn open(
            &self,
            locked: Vec<Vec<u8>>,
            _: &str,
        ) -> BoxFuture<'static, Result<Vec<Plain>, GuardFailed>> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            if self.says_no.load(Ordering::SeqCst) {
                return async { Err(GuardFailed::SaidNo) }.boxed();
            }
            let plain = |one: &Vec<u8>| Zeroizing::new(one[4..].iter().rev().copied().collect());
            let opened = locked.iter().map(plain).collect();
            async { Ok(opened) }.boxed()
        }
    }

    fn halves(vaults: &[Vault]) -> Vec<[u8; HALF]> {
        vaults.iter().map(|vault| *vault.private()).collect()
    }

    #[tokio::test]
    async fn a_vault_is_kept_locked_and_opens_after_the_app_starts_again() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("vaults/one.json");
        let chip = Arc::new(Pretend::default());
        let kept = Kept::read(chip.clone(), file.clone());
        assert_eq!(kept.vaults(), []);
        let (first, second) = (Vault::new(), Vault::new());
        let names = [first.name(), second.name()];
        let had = halves(&[first, second]);
        let again = |at: usize| Vault::from_private(names[at], had[at].into()).unwrap();
        kept.keep(vec![again(0)]).await.unwrap();
        kept.keep(vec![again(0), again(1)]).await.unwrap();
        assert_eq!(chip.asked(), 0, "keeping one opens nothing");

        let kept = Kept::read(chip.clone(), file.clone());
        assert_eq!(kept.vaults(), names);
        let opened = kept.open(&names, "").await.unwrap();
        assert_eq!(halves(&opened), had);
        assert_eq!(chip.asked(), 1, "once for both, kept apart as they are");
        let written = std::fs::read(&file).unwrap();
        let written: Vec<Together> = serde_json::from_slice(&written).unwrap();
        assert_eq!(written.len(), 2, "one it had is not locked again");
        for half in &had {
            let held = |one: &Together| one.locked.windows(HALF).any(|part| part == half);
            assert!(!written.iter().any(held), "only the chip's lock is on disk");
        }

        chip.says_no.store(true, Ordering::SeqCst);
        let refused = kept.open(&names[..1], "").await;
        assert_eq!(refused.err(), Some(GuardFailed::SaidNo));
        assert_eq!(kept.vaults(), names, "it can be asked again");
    }

    #[tokio::test]
    async fn one_whose_lock_stopped_working_is_kept_again_once_it_is_handed_over() {
        let folder = tempfile::tempdir().unwrap();
        let chip = Arc::new(Pretend::default());
        let kept = Kept::read(chip.clone(), folder.path().join("one.json"));
        let vault = Vault::new();
        let (name, half) = (vault.name(), *vault.private());
        kept.keep(vec![vault]).await.unwrap();
        chip.key.store(1, Ordering::SeqCst);
        assert_eq!(kept.vaults(), []);
        let handed = Vault::from_private(name, half.into()).unwrap();
        kept.keep(vec![handed]).await.unwrap();
        assert_eq!(kept.vaults(), [name]);
        assert_eq!(halves(&kept.open(&[name], "").await.unwrap()), [half]);
    }
}
