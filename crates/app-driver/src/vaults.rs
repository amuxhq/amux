//! The vaults this device can open, as its app keeps them: in a file, locked
//! by what only the device's own security chip opens, and only once the
//! person said yes.
//!
//! A vault opens every secret locked to it, so its private half is in the
//! clear only while it is being used, and is wiped after.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use app_core::approvals::{Answer, GivenKey};
use app_core::kit::{LetInWent, ProfileId, Request, Response};
use app_core::secrets::Typed;
use client::secrets::{
    self, Guard, GuardFailed, Guarding, NotDone, Opened, Said, Vault, VaultName,
};
use client::{Client, RpcError};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::time::Instant;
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

/// How long what needs the daemon to know of this app's vaults waits for it
/// to. It is told as the app opens, and again a moment after it restarted.
const GUARDS_WITHIN: Duration = Duration::from_secs(10);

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
    /// What is in the file, once that was read. It can't be at every time: an
    /// iPhone that was started again and not unlocked yet may start the app
    /// for a push, and lets it read no file.
    kept: Mutex<Option<InFile>>,
}

#[derive(Clone, Default)]
struct InFile {
    all: Vec<Together>,
    /// There is something in it that isn't vaults as this app writes them.
    damaged: bool,
}

impl Kept {
    fn new(chip: Arc<dyn Chip>, file: PathBuf) -> Self {
        Self {
            chip,
            file,
            kept: Mutex::default(),
        }
    }

    /// What is in the file, read now if it wasn't yet. Only a file that isn't
    /// there has none: one that can't be read may have the person's only copy,
    /// so it is an error each time, until it can.
    fn in_file<'a>(&self, kept: &'a mut Option<InFile>) -> Result<&'a mut InFile, GuardFailed> {
        if kept.is_none() {
            let read = match std::fs::read(&self.file) {
                Ok(bytes) => match serde_json::from_slice(&bytes) {
                    Ok(all) => InFile {
                        all,
                        damaged: false,
                    },
                    // It opens nothing, so this device is let in again, as when
                    // it is new.
                    Err(_) => InFile {
                        all: Vec::new(),
                        damaged: true,
                    },
                },
                Err(error) if error.kind() == ErrorKind::NotFound => InFile::default(),
                Err(error) => {
                    let said = "What opens your secrets can’t be read on this device just now";
                    return Err(failed(format!("{said}: {error}")));
                }
            };
            *kept = Some(read);
        }
        Ok(kept.get_or_insert_default())
    }

    /// Those whose lock still opens.
    fn working(&self) -> Result<Vec<Together>, GuardFailed> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let all = &self.in_file(&mut kept)?.all;
        let works = |one: &&Together| self.chip.opens(&one.locked);
        Ok(all.iter().filter(works).cloned().collect())
    }

    /// Puts the file somewhere it isn't written over.
    fn set_aside(&self) -> std::io::Result<()> {
        let aside = |at: u32| self.file.with_extension(format!("damaged-{at}"));
        let mut free = (1..).map(aside).filter(|to| !to.exists());
        free.next()
            .map_or(Ok(()), |to| std::fs::rename(&self.file, to))
    }
}

fn failed(why: impl std::fmt::Display) -> GuardFailed {
    GuardFailed::Failed(why.to_string())
}

/// The vaults in what one lock held.
fn taken_out(plain: &Plain) -> Result<Vec<Vault>, GuardFailed> {
    let vault = |one: &[u8; HALF * 2]| {
        let (name, half) = one.split_at(HALF);
        let mut private = Zeroizing::new([0; HALF]);
        private.copy_from_slice(half);
        Vault::from_private(VaultName::read(name).map_err(failed)?, private).map_err(failed)
    };
    let (all, _) = plain.as_chunks();
    all.iter().map(vault).collect()
}

impl Guard for Kept {
    fn vaults(&self) -> Result<Vec<VaultName>, GuardFailed> {
        let mut vaults: Vec<VaultName> = Vec::new();
        for name in self.working()?.iter().flat_map(|one| &one.vaults) {
            if let Ok(name) = VaultName::read(name)
                && !vaults.contains(&name)
            {
                vaults.push(name);
            }
        }
        Ok(vaults)
    }

    async fn open(&self, vaults: &[VaultName], why: &str) -> Result<Vec<Vault>, GuardFailed> {
        let mut left = vaults.to_vec();
        let mut locked = Vec::new();
        for one in self.working()? {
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
        // Ahead of asking the person anything.
        let had = self.vaults()?;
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
        let kept = self.in_file(&mut kept)?;
        let mut now = kept.all.clone();
        now.retain(|one| self.chip.opens(&one.locked));
        now.push(Together {
            vaults: names,
            locked,
        });
        let folder = self.file.parent().unwrap_or(Path::new(""));
        std::fs::create_dir_all(folder).map_err(failed)?;
        let written = serde_json::to_vec(&now).map_err(failed)?;
        if kept.damaged {
            self.set_aside().map_err(failed)?;
            kept.damaged = false;
        }
        os::fs::write_durably(&self.file, &written).map_err(failed)?;
        kept.all = now;
        Ok(())
    }
}

/// One profile's vaults, and the daemon's knowing that this app guards them.
struct Held {
    kept: Arc<Kept>,
    guarding: watch::Sender<Option<Arc<Guarding<Kept>>>>,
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
        self.guarding.send_replace(guarding);
    }

    /// The vault to save a new secret to, once the daemon knows of what this
    /// app guards. One that forgets it meanwhile is told again.
    async fn vault_to_save_to(&self) -> Result<VaultName, NotDone> {
        let until = Instant::now() + GUARDS_WITHIN;
        let mut told = self.guarding.subscribe();
        loop {
            let up = |now: &Option<Arc<Guarding<Kept>>>| {
                now.as_ref().is_some_and(|guarding| !guarding.has_ended())
            };
            let guarding = match tokio::time::timeout_at(until, told.wait_for(up)).await {
                Ok(Ok(now)) => now.clone(),
                _ => None,
            };
            let gone = || RpcError::Transport("amux isn’t ready yet. Try again.".to_owned());
            let guarding = guarding.ok_or_else(gone)?;
            match guarding.vault_to_save_to().await {
                Err(NotDone::Rpc(_)) if guarding.has_ended() => {}
                vault => return vault,
            }
        }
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
                kept: Arc::new(Kept::new(self.chip.clone(), file)),
                guarding: watch::Sender::new(None),
            })
        });
        held.clone()
    }

    /// Guards the profile's vaults on this device, `own`, until its daemon
    /// ends that. Not begun while they can't be read, so the daemon goes on
    /// knowing what it was last told.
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
            let secret_id = Self::say(client, &held, typed).await?;
            let answer = wire::SaveSecretResponse { secret_id };
            return Ok(Some(Response::SaveSecret(Box::new(answer))));
        }
        if typed.vault.is_none() {
            let vault = held.vault_to_save_to().await?;
            typed.vault = Some(vault.as_bytes().to_vec());
        }
        Ok(None)
    }

    /// The saved keys an answer names, having asked the person once for all of
    /// them. The site it adds to one is kept first: the person is told what
    /// went wrong while nothing was sent yet.
    pub(crate) async fn opens(
        &self,
        client: &Client,
        profile: &ProfileId,
        answer: &Answer,
    ) -> Result<Vec<Opened>, NotDone> {
        let mut ids: Vec<&Vec<u8>> = Vec::new();
        let given = answer.requests.iter().flat_map(|one| &one.allowed);
        for given in given.flatten() {
            if let GivenKey::Saved(id) = &given.key
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let held = self.of(profile);
        let secrets = client.secrets();
        let now = secrets.now().await?.secrets;
        let saved = ids.iter().map(|id| now.iter().find(|one| one.id == **id));
        let saved: Option<Vec<_>> = saved.collect();
        let saved = saved.ok_or(NotDone::CannotOpen)?;
        let opened = secrets::open(&*held.kept, &saved, &answer.why).await?;
        if let Some(saves) = &answer.saves
            && let Some(one) = opened.iter().find(|one| one.id == saves.secret)
        {
            let mut said = Said {
                name: one.about.name.clone(),
                description: one.about.description.clone(),
                websites: one.about.websites.clone(),
            };
            said.websites.push(saves.website.clone());
            secrets.say(one, said).await?;
        }
        Ok(opened)
    }

    /// Says something else of a secret, which keeps its key.
    async fn say(client: &Client, held: &Held, typed: &Typed) -> Result<Vec<u8>, NotDone> {
        let secrets = client.secrets();
        let now = secrets.now().await?.secrets;
        let mut now = now.into_iter();
        let old = now.find(|one| Some(&one.id) == typed.replaces.as_ref());
        let old = old.ok_or(NotDone::CannotOpen)?;
        let said = crate::carry::said(typed);
        let changed = secrets.change(&*held.kept, &old, said, None, &typed.why);
        changed.await.map(|id| id.as_bytes().to_vec())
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
        let kept = Kept::new(chip.clone(), file.clone());
        assert_eq!(kept.vaults().unwrap(), []);
        let (first, second) = (Vault::new(), Vault::new());
        let names = [first.name(), second.name()];
        let had = halves(&[first, second]);
        let again = |at: usize| Vault::from_private(names[at], had[at].into()).unwrap();
        kept.keep(vec![again(0)]).await.unwrap();
        kept.keep(vec![again(0), again(1)]).await.unwrap();
        assert_eq!(chip.asked(), 0, "keeping one opens nothing");

        let kept = Kept::new(chip.clone(), file.clone());
        assert_eq!(kept.vaults().unwrap(), names);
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
        assert_eq!(kept.vaults().unwrap(), names, "it can be asked again");
    }

    #[tokio::test]
    async fn one_whose_lock_stopped_working_is_kept_again_once_it_is_handed_over() {
        let folder = tempfile::tempdir().unwrap();
        let chip = Arc::new(Pretend::default());
        let kept = Kept::new(chip.clone(), folder.path().join("one.json"));
        let vault = Vault::new();
        let (name, half) = (vault.name(), *vault.private());
        kept.keep(vec![vault]).await.unwrap();
        chip.key.store(1, Ordering::SeqCst);
        assert_eq!(kept.vaults().unwrap(), []);
        let handed = Vault::from_private(name, half.into()).unwrap();
        kept.keep(vec![handed]).await.unwrap();
        assert_eq!(kept.vaults().unwrap(), [name]);
        assert_eq!(halves(&kept.open(&[name], "").await.unwrap()), [half]);
    }

    /// As on an iPhone started again, before it is unlocked.
    #[tokio::test]
    async fn a_file_that_cannot_be_read_yet_is_not_taken_for_no_vaults() {
        let folder = tempfile::tempdir().unwrap();
        let (file, away) = (folder.path().join("one.json"), folder.path().join("away"));
        let chip = Arc::new(Pretend::default());
        let vault = Vault::new();
        let (name, half) = (vault.name(), *vault.private());
        let kept = Kept::new(chip.clone(), file.clone());
        kept.keep(vec![vault]).await.unwrap();

        // A folder is there and reads as no file, whoever runs this.
        std::fs::rename(&file, &away).unwrap();
        std::fs::create_dir(&file).unwrap();
        let kept = Kept::new(chip, file.clone());
        kept.vaults().unwrap_err();
        assert!(kept.open(&[name], "").await.is_err());
        kept.keep(vec![Vault::new()]).await.unwrap_err();

        std::fs::remove_dir(&file).unwrap();
        std::fs::rename(&away, &file).unwrap();
        assert_eq!(kept.vaults().unwrap(), [name], "it is read again");
        let other = Vault::new();
        let both = [name, other.name()];
        kept.keep(vec![other]).await.unwrap();
        assert_eq!(kept.vaults().unwrap(), both);
        assert_eq!(halves(&kept.open(&[name], "").await.unwrap()), [half]);
    }

    #[tokio::test]
    async fn a_file_that_is_no_vaults_is_set_aside_and_not_written_over() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("one.json");
        let chip = Arc::new(Pretend::default());
        for (at, torn) in ["torn", "torn again"].into_iter().enumerate() {
            std::fs::write(&file, torn).unwrap();
            let kept = Kept::new(chip.clone(), file.clone());
            assert_eq!(kept.vaults().unwrap(), []);
            assert_eq!(
                std::fs::read_to_string(&file).unwrap(),
                torn,
                "only looked at"
            );
            let vault = Vault::new();
            let name = vault.name();
            kept.keep(vec![vault]).await.unwrap();
            let aside = file.with_extension(format!("damaged-{}", at + 1));
            assert_eq!(std::fs::read_to_string(aside).unwrap(), torn);
            let kept = Kept::new(chip.clone(), file.clone());
            assert_eq!(kept.vaults().unwrap(), [name]);
        }
    }
}
