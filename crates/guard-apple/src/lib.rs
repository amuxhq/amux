//! What a Mac and an iPhone lock a person's secrets with: a key that never
//! leaves the Secure Enclave, and that the system uses only once the person
//! showed their face or finger, or typed the device's passcode.
//!
//! Locking takes only the key's public half, so nobody is asked for that.

#![cfg(target_vendor = "apple")]

use std::ptr::{NonNull, null_mut};
use std::sync::{Arc, Mutex, PoisonError};

use app_driver::{Chip, GuardFailed, Plain};
use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use objc2::rc::Retained;
use objc2_core_foundation::{
    CFBoolean, CFData, CFDictionary, CFError, CFNumber, CFRetained, CFString, CFType,
    kCFAllocatorNull,
};
use objc2_foundation::NSString;
use objc2_local_authentication::{LAContext, LAError, LAPolicy};
use objc2_security::{
    SecAccessControl, SecAccessControlCreateFlags, SecCopyErrorMessageString, SecItemCopyMatching,
    SecKey, errSecItemNotFound, errSecSuccess, errSecUserCanceled, kSecAttrAccessControl,
    kSecAttrAccessGroup, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, kSecAttrApplicationTag,
    kSecAttrIsPermanent, kSecAttrKeySizeInBits, kSecAttrKeyType, kSecAttrKeyTypeECSECPrimeRandom,
    kSecAttrTokenID, kSecAttrTokenIDSecureEnclave, kSecClass, kSecClassKey,
    kSecKeyAlgorithmECIESEncryptionCofactorX963SHA256AESGCM, kSecPrivateKeyAttrs, kSecReturnRef,
    kSecUseAuthenticationContext, kSecUseDataProtectionKeychain,
};
use zeroize::{Zeroize as _, Zeroizing};

/// What the key goes by in the keychain.
const NAME: &[u8] = b"sh.amux.secrets";
/// How long the key's public half is, which everything it locked begins with.
const PUBLIC: usize = 65;

type Done<T> = Result<T, GuardFailed>;
type Key = CFRetained<SecKey>;

/// This device's Secure Enclave, as this app uses it.
#[derive(Clone)]
pub struct Enclave {
    /// Where its key is.
    keys: Keys,
    /// Held while the key is looked for and made, so that there is one.
    making: Arc<Mutex<()>>,
}

#[derive(Clone)]
enum Keys {
    /// In the keychain, for this group: programs that aren't in it can't use
    /// the key, even if the person says yes to them.
    Keychain(Arc<str>),
    /// Beside what it locked. Any program that reads that file can have the
    /// person asked, so this is only for a build that no group takes.
    #[cfg(target_os = "macos")]
    Beside,
}

impl Enclave {
    /// Through the keychain where this app is signed for it, as every one
    /// that is released is.
    #[cfg(target_os = "macos")]
    pub fn of_this_app() -> Self {
        use objc2_security::SecTask;

        let name = CFString::from_static_str("com.apple.application-identifier");
        let task = unsafe { SecTask::from_self(None) };
        let group = task.and_then(|task| unsafe { task.value_for_entitlement(&name, null_mut()) });
        let group = group.and_then(|group| Some(group.downcast_ref::<CFString>()?.to_string()));
        Self::with(group.map_or(Keys::Beside, |group| Keys::Keychain(group.into())))
    }

    /// Through the keychain, in the group that is this app's alone: the first
    /// it is signed for, which it would get unnamed, it shares with what
    /// shows its notifications.
    #[cfg(not(target_os = "macos"))]
    pub fn of_this_app() -> Self {
        use objc2_foundation::{NSBundle, ns_string};

        let bundle = NSBundle::mainBundle();
        let group = bundle.objectForInfoDictionaryKey(ns_string!("AmuxSecretsKeychainGroup"));
        let group = group.and_then(|group| group.downcast::<NSString>().ok());
        let group = group.map(|group| group.to_string()).unwrap_or_default();
        Self::with(Keys::Keychain(group.into()))
    }

    fn with(keys: Keys) -> Self {
        Self {
            keys,
            making: Arc::default(),
        }
    }

    /// The folder for what it locks: another for each way of keeping the key,
    /// as neither opens what the other locked.
    pub fn folder(&self) -> &'static str {
        match self.keys {
            Keys::Keychain(_) => "secrets",
            #[cfg(target_os = "macos")]
            Keys::Beside => "secrets-unsigned",
        }
    }

    fn lock_now(&self, plain: &Plain) -> Done<Vec<u8>> {
        there_is_a_passcode()?;
        let _one = self.making.lock().unwrap_or_else(PoisonError::into_inner);
        let (key, beside) = match &self.keys {
            Keys::Keychain(group) => {
                let found = in_keychain(group, &quietly())?;
                let key = found.map_or_else(|| made(Some(group)), Ok)?;
                (key, Vec::new())
            }
            #[cfg(target_os = "macos")]
            Keys::Beside => {
                let key = made(None)?;
                let itself = beside::written(&key)?;
                (key, itself)
            }
        };
        let public = unsafe { key.public_key() }.ok_or_else(no_key)?;
        // Read where it is, so that there is no copy of it to wipe.
        let length = plain.len().try_into().map_err(failed)?;
        let text =
            unsafe { CFData::with_bytes_no_copy(None, plain.as_ptr(), length, kCFAllocatorNull) };
        let text = text.ok_or_else(no_key)?;
        let locked = went(|error| unsafe {
            let how = kSecKeyAlgorithmECIESEncryptionCofactorX963SHA256AESGCM;
            public.encrypted_data(how, &text, error)
        })?;
        Ok([written(&public)?, beside, locked.to_vec()].concat())
    }

    /// The key that locked `locked` and what of it is the lock, or none where
    /// that key is gone.
    fn key_of<'a>(&self, locked: &'a [u8], asks: &LAContext) -> Done<Option<(Key, &'a [u8])>> {
        let Some((public, rest)) = locked.split_at_checked(PUBLIC) else {
            return Ok(None);
        };
        let (key, rest) = match &self.keys {
            Keys::Keychain(group) => (in_keychain(group, asks)?, rest),
            #[cfg(target_os = "macos")]
            Keys::Beside => match beside::read(rest, asks) {
                Some((key, rest)) => (Some(key), rest),
                None => (None, rest),
            },
        };
        let Some(key) = key else { return Ok(None) };
        let its = unsafe { key.public_key() }.ok_or_else(no_key)?;
        Ok((written(&its)? == public).then_some((key, rest)))
    }

    fn open_now(&self, locked: &[Vec<u8>], why: &str) -> Done<Vec<Plain>> {
        // One for all of them, so the person is asked once, and never one
        // that was asked with before.
        let asks = unsafe { LAContext::new() };
        unsafe { asks.setLocalizedReason(&NSString::from_str(&worded(why))) };
        let open = |locked: &Vec<u8>| {
            let (key, lock) = self.key_of(locked, &asks)?.ok_or_else(no_key)?;
            let lock = CFData::from_bytes(lock);
            let opened = went(|error| unsafe {
                let how = kSecKeyAlgorithmECIESEncryptionCofactorX963SHA256AESGCM;
                key.decrypted_data(how, &lock, error)
            })?;
            let plain = Zeroizing::new(opened.to_vec());
            // The system leaves its own copy as it is. Nobody else has it.
            if let Some(bytes) = NonNull::new(opened.byte_ptr().cast_mut()) {
                unsafe { std::slice::from_raw_parts_mut(bytes.as_ptr(), plain.len()) }.zeroize();
            }
            Ok(plain)
        };
        locked.iter().map(open).collect()
    }
}

impl Chip for Enclave {
    fn opens(&self, locked: &[u8]) -> bool {
        // What can't be looked at just now, as while the device is locked, is
        // not gone.
        let key = self.key_of(locked, &quietly());
        key.map_or(true, |key| key.is_some())
    }

    fn lock(&self, plain: Plain) -> BoxFuture<'static, Done<Vec<u8>>> {
        let this = self.clone();
        apart(move || this.lock_now(&plain))
    }

    fn open(&self, locked: Vec<Vec<u8>>, why: &str) -> BoxFuture<'static, Done<Vec<Plain>>> {
        let (this, why) = (self.clone(), why.to_owned());
        apart(move || this.open_now(&locked, &why))
    }
}

/// Where waiting for the person holds up nothing else.
fn apart<T: Send + 'static>(
    does: impl FnOnce() -> Done<T> + Send + 'static,
) -> BoxFuture<'static, Done<T>> {
    async { (tokio::task::spawn_blocking(does).await).unwrap_or_else(|gone| Err(failed(gone))) }
        .boxed()
}

fn failed(why: impl std::fmt::Display) -> GuardFailed {
    GuardFailed::Failed(why.to_string())
}

fn no_key() -> GuardFailed {
    failed("The key that locks your secrets can’t be used on this device.")
}

/// A Mac puts the reason into a sentence of its own, “amux is trying to …”; an
/// iPhone shows it by itself.
fn worded(why: &str) -> String {
    let mut letters = why.chars();
    match letters.next() {
        Some(first) if cfg!(not(target_os = "macos")) => {
            first.to_uppercase().chain(letters).collect()
        }
        _ => why.to_owned(),
    }
}

/// Uses a key as far as goes with nobody asked.
fn quietly() -> Retained<LAContext> {
    let asks = unsafe { LAContext::new() };
    unsafe { asks.setInteractionNotAllowed(true) };
    asks
}

/// Without one the system makes no such key, and says so in no words for a
/// person.
fn there_is_a_passcode() -> Done<()> {
    let asks = unsafe { LAContext::new() };
    match unsafe { asks.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication) } {
        Err(error) if error.code() == LAError::PasscodeNotSet.0 => {
            Err(failed(if cfg!(target_os = "macos") {
                "Your secrets are locked with this Mac’s password, and it has none. Set one first."
            } else {
                "Your secrets are locked with this iPhone’s passcode, and it has none. Set one first."
            }))
        }
        _ => Ok(()),
    }
}

type Attributes = CFDictionary<CFString, CFType>;

fn attributes(all: &[(&CFString, &CFType)]) -> CFRetained<Attributes> {
    let (names, values): (Vec<_>, Vec<_>) = all.iter().copied().unzip();
    CFDictionary::from_slices(&names, &values)
}

/// A context as an attribute.
fn asking(asks: &LAContext) -> &CFType {
    // An object of Objective-C is one of Core Foundation.
    unsafe { &*std::ptr::from_ref(asks).cast() }
}

/// The key in the keychain, to be used as `asks` says; none where it was never
/// made or is gone.
fn in_keychain(group: &str, asks: &LAContext) -> Done<Option<Key>> {
    let (group, name) = (CFString::from_str(group), CFData::from_bytes(NAME));
    let yes = CFBoolean::new(true);
    let query = unsafe {
        attributes(&[
            (kSecClass, kSecClassKey),
            (kSecAttrApplicationTag, &name),
            (kSecAttrAccessGroup, &group),
            (kSecUseDataProtectionKeychain, yes),
            (kSecUseAuthenticationContext, asking(asks)),
            (kSecReturnRef, yes),
        ])
    };
    let mut found = std::ptr::null();
    let status = unsafe { SecItemCopyMatching(query.as_opaque(), &raw mut found) };
    #[expect(non_upper_case_globals, reason = "the system's names")]
    match status {
        errSecSuccess => {
            let found = NonNull::new(found.cast_mut()).ok_or_else(no_key)?;
            // What a query for a key's reference finds.
            Ok(Some(unsafe { CFRetained::from_raw(found.cast()) }))
        }
        errSecItemNotFound => Ok(None),
        status => {
            let said = unsafe { SecCopyErrorMessageString(status, null_mut()) };
            let said = said.map(|said| said.to_string()).unwrap_or_default();
            Err(failed(format!("{said} ({status})")))
        }
    }
}

/// Makes the key, to stay in the keychain where there is a group for it.
fn made(group: Option<&str>) -> Done<Key> {
    let access = went(|error| unsafe {
        let when = kSecAttrAccessibleWhenUnlockedThisDeviceOnly;
        let how = SecAccessControlCreateFlags::PrivateKeyUsage
            | SecAccessControlCreateFlags::UserPresence;
        SecAccessControl::with_flags(None, when, how, error)
    })?;
    let (name, bits) = (CFData::from_bytes(NAME), CFNumber::new_i32(256));
    let group = group.map(CFString::from_str);
    let mut its: Vec<(&CFString, &CFType)> = unsafe {
        vec![
            (kSecAttrIsPermanent, CFBoolean::new(group.is_some())),
            (kSecAttrAccessControl, &access),
        ]
    };
    if let Some(group) = &group {
        its.push((unsafe { kSecAttrApplicationTag }, &name));
        its.push((unsafe { kSecAttrAccessGroup }, group));
    }
    let its = attributes(&its);
    let key = unsafe {
        attributes(&[
            (kSecAttrKeyType, kSecAttrKeyTypeECSECPrimeRandom),
            (kSecAttrKeySizeInBits, &bits),
            (kSecAttrTokenID, kSecAttrTokenIDSecureEnclave),
            (kSecUseDataProtectionKeychain, CFBoolean::new(true)),
            (kSecPrivateKeyAttrs, its.as_opaque()),
        ])
    };
    went(|error| unsafe { SecKey::new_random_key(key.as_opaque(), error) })
}

/// A key's public half, as bytes.
fn written(public: &SecKey) -> Done<Vec<u8>> {
    let bytes = went(|error| unsafe { public.external_representation(error) })?;
    Ok(bytes.to_vec())
}

/// What `does` answers, or why it answers nothing.
fn went<T: objc2_core_foundation::Type>(
    does: impl FnOnce(*mut *mut CFError) -> Option<CFRetained<T>>,
) -> Done<CFRetained<T>> {
    let mut error = null_mut();
    if let Some(done) = does(&raw mut error) {
        return Ok(done);
    }
    let error = NonNull::new(error).map(|error| unsafe { CFRetained::from_raw(error) });
    Err(error.map_or_else(no_key, |error| {
        let domain = error.domain().map(|domain| domain.to_string());
        if said_no(&domain.unwrap_or_default(), error.code()) {
            return GuardFailed::SaidNo;
        }
        failed(&*error)
    }))
}

/// Whether an error is the person's no, or the prompt going away with nothing
/// decided, as when the device is locked.
fn said_no(domain: &str, code: isize) -> bool {
    let away = [
        LAError::UserCancel,
        LAError::SystemCancel,
        LAError::AppCancel,
    ];
    match domain {
        "com.apple.LocalAuthentication" => away.iter().any(|one| one.0 == code),
        // Canceled by the user.
        "CryptoTokenKit" => code == -4,
        "NSOSStatusErrorDomain" => code == errSecUserCanceled as isize,
        _ => false,
    }
}

/// A key kept beside what it locked: its bytes are for this device's Secure
/// Enclave alone.
#[cfg(target_os = "macos")]
mod beside {
    use objc2_security::{kSecAttrKeyClass, kSecAttrKeyClassPrivate};

    use super::*;

    /// What the system calls those bytes. It has no public name, so no build
    /// that is released comes here.
    fn its_bytes() -> CFRetained<CFString> {
        CFString::from_static_str("toid")
    }

    pub fn written(key: &SecKey) -> Done<Vec<u8>> {
        let all = unsafe { key.attributes() }.ok_or_else(no_key)?;
        let all: CFRetained<Attributes> = unsafe { CFRetained::cast_unchecked(all) };
        let bytes = all.get(&its_bytes()).ok_or_else(no_key)?;
        let bytes = bytes.downcast_ref::<CFData>().ok_or_else(no_key)?.to_vec();
        let length = u16::try_from(bytes.len()).map_err(failed)?;
        Ok([&length.to_be_bytes(), &*bytes].concat())
    }

    /// The key that is written at the start of `from`, and what comes after.
    pub fn read<'a>(from: &'a [u8], asks: &LAContext) -> Option<(Key, &'a [u8])> {
        let (length, from) = from.split_first_chunk()?;
        let (bytes, rest) = from.split_at_checked(u16::from_be_bytes(*length).into())?;
        let (name, bytes) = (its_bytes(), CFData::from_bytes(bytes));
        let key = unsafe {
            attributes(&[
                (kSecAttrKeyType, kSecAttrKeyTypeECSECPrimeRandom),
                (kSecAttrKeyClass, kSecAttrKeyClassPrivate),
                (kSecAttrTokenID, kSecAttrTokenIDSecureEnclave),
                (&name, &bytes),
                (kSecUseAuthenticationContext, asking(asks)),
            ])
        };
        let none = CFData::from_bytes(&[]);
        let key = went(|error| unsafe { SecKey::with_data(&none, key.as_opaque(), error) });
        Some((key.ok()?, rest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_persons_no_and_a_prompt_put_away_are_no_failure() {
        let auth = "com.apple.LocalAuthentication";
        for (domain, code) in [(auth, -2), (auth, -4), (auth, -9)] {
            assert!(said_no(domain, code), "{domain} {code}");
        }
        assert!(said_no("CryptoTokenKit", -4));
        assert!(said_no("NSOSStatusErrorDomain", -128));
        // Too many wrong fingers, no passcode, and a key it can't reach.
        for (domain, code) in [(auth, -1), (auth, -5), ("NSOSStatusErrorDomain", -34018)] {
            assert!(!said_no(domain, code), "{domain} {code}");
        }
    }

    /// Runs with nobody asked: what would ask is told not to.
    #[test]
    #[ignore = "needs a Mac with a Secure Enclave, which a runner has none of"]
    #[cfg(target_os = "macos")]
    fn what_the_enclave_locked_opens_for_nobody_who_was_not_asked() {
        let enclave = Enclave::with(Keys::Beside);
        let plain = Zeroizing::new(b"made up".to_vec());
        let locked = enclave.lock_now(&plain).unwrap();
        assert!(enclave.opens(&locked));
        assert!(!locked.windows(plain.len()).any(|part| part == &**plain));
        let mut other = locked.clone();
        other[1] ^= 1;
        assert!(!enclave.opens(&other), "it was locked with another key");
        let (key, lock) = enclave.key_of(&locked, &quietly()).unwrap().unwrap();
        let lock = CFData::from_bytes(lock);
        let how = unsafe { kSecKeyAlgorithmECIESEncryptionCofactorX963SHA256AESGCM };
        went(|error| unsafe { key.decrypted_data(how, &lock, error) }).unwrap_err();
    }
}
