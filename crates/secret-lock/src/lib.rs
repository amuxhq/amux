//! The lock on a person's secrets.
//!
//! A [`Vault`] is a key pair. Anyone who knows its public half, its
//! [`VaultName`], can lock a secret to it, and only its private half opens
//! one. Each of a person's devices that may open secrets has a copy of that
//! half, which it gets from another in a [hand-over](Vault::hand_over).
//!
//! Both seals are HPKE in base mode with X25519, HKDF-SHA256 and
//! ChaCha20-Poly1305: the encapsulated key, then the ciphertext. They are
//! promises, kept in files and spoken between versions. The README has what
//! each is bound to.

use std::fmt;

use hpke::aead::ChaCha20Poly1305;
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable as _, Kem as _, OpModeR, OpModeS, Serializable as _};
use zeroize::Zeroizing;

type Public = <X25519HkdfSha256 as hpke::Kem>::PublicKey;
type Private = <X25519HkdfSha256 as hpke::Kem>::PrivateKey;
type Encapsulated = <X25519HkdfSha256 as hpke::Kem>::EncappedKey;

/// What each seal is for. One made for the one use opens for no other.
const SECRET: &[u8] = b"amux secret 1";
const HAND_OVER: &[u8] = b"amux vault 1";

/// How long each half of a key pair is, and the encapsulated key.
const HALF: usize = 32;

/// A record's or a device's id.
pub type Id = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// Nothing can be sealed to it.
    #[error("that is no public key")]
    NotAKey,
    /// It was made for something else, or changed since.
    #[error("it doesn't open")]
    DoesNotOpen,
    #[error("that is another vault's private half")]
    OtherVault,
}

/// A vault's public half, which is also what it goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VaultName([u8; HALF]);

impl VaultName {
    pub fn read(bytes: &[u8]) -> Result<Self, Refused> {
        Ok(Self(bytes.try_into().map_err(|_| Refused::NotAKey)?))
    }

    pub fn as_bytes(&self) -> &[u8; HALF] {
        &self.0
    }

    /// Locks `key` for the record `id`, which says `about` of it. Changing
    /// any of them, or the vault, breaks the lock.
    pub fn lock(&self, id: &Id, about: &[u8], key: &Key) -> Result<Vec<u8>, Refused> {
        seal(&self.0, SECRET, &secret(id, self, about), &key.0)
    }
}

/// What opens secrets: a vault's private half. It is wiped once let go of,
/// so an app opens what it needs and lets go of it at once.
pub struct Vault {
    name: VaultName,
    private: Zeroizing<[u8; HALF]>,
}

impl Vault {
    /// A new one, which nothing is locked to yet.
    #[expect(clippy::new_without_default, reason = "each is another")]
    pub fn new() -> Self {
        let (private, public) = X25519HkdfSha256::gen_keypair();
        Self {
            name: name_of(&public),
            private: bytes_of(&private),
        }
    }

    /// The vault `name` again, from the half a device kept.
    pub fn from_private(name: VaultName, private: Zeroizing<[u8; HALF]>) -> Result<Self, Refused> {
        let half = Private::from_bytes(&*private).map_err(|_| Refused::OtherVault)?;
        match name_of(&X25519HkdfSha256::sk_to_pk(&half)) == name {
            true => Ok(Self { name, private }),
            false => Err(Refused::OtherVault),
        }
    }

    pub fn name(&self) -> VaultName {
        self.name
    }

    /// The half that opens, for the device to guard in its own way and for
    /// nothing else.
    pub fn private(&self) -> &[u8; HALF] {
        &self.private
    }

    /// Opens what [`VaultName::lock`] locked, where the record is still what
    /// it was locked with.
    pub fn open(&self, id: &Id, about: &[u8], locked: &[u8]) -> Result<Key, Refused> {
        let bound_to = secret(id, &self.name, about);
        open(&self.private, SECRET, &bound_to, locked).map(Key)
    }

    /// Seals this vault for the device `to`, which made `opener` for this
    /// once ([`Opener::public`]).
    pub fn hand_over(&self, opener: &[u8], from: &Id, to: &Id) -> Result<Vec<u8>, Refused> {
        let bound_to = hand_over(&self.name, from, to);
        seal(opener, HAND_OVER, &bound_to, &*self.private)
    }
}

/// What a device is let in with: a key pair of its own, made for one
/// hand-over and wiped after it.
pub struct Opener {
    public: [u8; HALF],
    private: Zeroizing<[u8; HALF]>,
}

impl Opener {
    #[expect(clippy::new_without_default, reason = "each is another")]
    pub fn new() -> Self {
        let (private, public) = X25519HkdfSha256::gen_keypair();
        Self {
            public: name_of(&public).0,
            private: bytes_of(&private),
        }
    }

    /// What the other device seals to.
    pub fn public(&self) -> &[u8; HALF] {
        &self.public
    }

    /// Opens the vault `name` that the device `from` handed to this one, `to`,
    /// and checks that it is that vault.
    pub fn open(
        &self,
        name: VaultName,
        from: &Id,
        to: &Id,
        sealed: &[u8],
    ) -> Result<Vault, Refused> {
        let bound_to = hand_over(&name, from, to);
        let opened = open(&self.private, HAND_OVER, &bound_to, sealed)?;
        let mut private = Zeroizing::new([0; HALF]);
        if opened.len() != HALF {
            return Err(Refused::DoesNotOpen);
        }
        private.copy_from_slice(&opened);
        Vault::from_private(name, private)
    }
}

/// A person's key or password, as they typed it. It is wiped once let go of.
pub struct Key(Zeroizing<Vec<u8>>);

impl Key {
    /// Takes the text itself, so that no copy of it stays behind.
    pub fn new(typed: String) -> Self {
        Self(Zeroizing::new(typed.into_bytes()))
    }

    /// Only for using it: every copy made of this is the caller's to wipe.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

macro_rules! says_only_what_it_is {
    ($($kept:ident),*) => {$(
        impl fmt::Debug for $kept {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(stringify!($kept))
            }
        }
    )*};
}

says_only_what_it_is!(Vault, Opener, Key);

/// What a locked secret is bound to. All but the last are of one length, so
/// no two records are the same bytes.
fn secret(id: &Id, vault: &VaultName, about: &[u8]) -> Vec<u8> {
    [&id[..], &vault.0, about].concat()
}

fn hand_over(vault: &VaultName, from: &Id, to: &Id) -> Vec<u8> {
    [&vault.0[..], from, to].concat()
}

fn name_of(public: &Public) -> VaultName {
    let mut name = [0; HALF];
    public.write_exact(&mut name);
    VaultName(name)
}

fn bytes_of(private: &Private) -> Zeroizing<[u8; HALF]> {
    let mut bytes = Zeroizing::new([0; HALF]);
    private.write_exact(&mut *bytes);
    bytes
}

fn seal(to: &[u8], purpose: &[u8], bound_to: &[u8], plain: &[u8]) -> Result<Vec<u8>, Refused> {
    let to = Public::from_bytes(to).map_err(|_| Refused::NotAKey)?;
    // It fails for nothing but a public key that every secret would come out
    // the same with.
    let (encapsulated, sealed) = hpke::single_shot_seal::<
        ChaCha20Poly1305,
        HkdfSha256,
        X25519HkdfSha256,
    >(&OpModeS::Base, &to, purpose, plain, bound_to)
    .map_err(|_| Refused::NotAKey)?;
    Ok([&encapsulated.to_bytes()[..], &sealed].concat())
}

fn open(
    private: &[u8; HALF],
    purpose: &[u8],
    bound_to: &[u8],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, Refused> {
    let opened = || {
        let (encapsulated, sealed) = sealed.split_at_checked(HALF)?;
        hpke::single_shot_open::<ChaCha20Poly1305, HkdfSha256, X25519HkdfSha256>(
            &OpModeR::Base,
            &Private::from_bytes(private).ok()?,
            &Encapsulated::from_bytes(encapsulated).ok()?,
            purpose,
            sealed,
            bound_to,
        )
        .ok()
    };
    opened().map(Zeroizing::new).ok_or(Refused::DoesNotOpen)
}

#[cfg(test)]
mod tests;
