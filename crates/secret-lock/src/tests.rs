use proptest::prelude::*;

use super::*;

const RECORD: Id = [0x11; 16];
const MAC: Id = [0x22; 16];
const PHONE: Id = [0x33; 16];
const ABOUT: &[u8] = b"about the key";
const TYPED: &str = "correct horse";

fn key(typed: &str) -> Key {
    Key::new(typed.to_owned())
}

fn locked(vault: &Vault) -> Vec<u8> {
    vault.name().lock(&RECORD, ABOUT, &key(TYPED)).unwrap()
}

fn handed(vault: &Vault, opener: &Opener) -> Vec<u8> {
    vault.hand_over(opener.public(), &MAC, &PHONE).unwrap()
}

fn refused<T: fmt::Debug>(opened: Result<T, Refused>) -> bool {
    opened.unwrap_err() == Refused::DoesNotOpen
}

#[test]
fn a_secret_opens_only_as_the_record_it_was_locked_in() {
    let vault = Vault::new();
    let locked = locked(&vault);
    let opened = vault.open(&RECORD, ABOUT, &locked).unwrap();
    assert_eq!(opened.as_bytes(), TYPED.as_bytes());

    assert!(refused(vault.open(&MAC, ABOUT, &locked)), "another record");
    assert!(refused(vault.open(&RECORD, b"about the Key", &locked)));
    assert!(refused(vault.open(&RECORD, b"", &locked)));
    assert!(refused(Vault::new().open(&RECORD, ABOUT, &locked)));
    // The private half is right and what the record calls its vault isn't.
    let misnamed = Vault {
        name: Vault::new().name(),
        private: Zeroizing::new(*vault.private()),
    };
    assert!(refused(misnamed.open(&RECORD, ABOUT, &locked)));
}

#[test]
fn a_vault_opens_only_for_the_device_and_the_opener_it_was_sealed_for() {
    let (vault, opener) = (Vault::new(), Opener::new());
    let sealed = handed(&vault, &opener);
    let there = opener.open(vault.name(), &MAC, &PHONE, &sealed).unwrap();
    assert_eq!(there.name(), vault.name());
    let opened = there.open(&RECORD, ABOUT, &locked(&vault)).unwrap();
    assert_eq!(opened.as_bytes(), TYPED.as_bytes());

    let name = vault.name();
    assert!(refused(opener.open(name, &RECORD, &PHONE, &sealed)));
    assert!(refused(opener.open(name, &MAC, &RECORD, &sealed)));
    assert!(refused(opener.open(name, &PHONE, &MAC, &sealed)));
    assert!(refused(opener.open(
        Vault::new().name(),
        &MAC,
        &PHONE,
        &sealed
    )));
    assert!(refused(Opener::new().open(name, &MAC, &PHONE, &sealed)));
}

/// Both are bound to the same bytes here and sealed to the same key, so only
/// what each is for tells them apart.
#[test]
fn neither_seal_passes_for_the_other() {
    let vault = Vault::new();
    let name = vault.name();
    let opener = Opener {
        public: name.0,
        private: Zeroizing::new(*vault.private()),
    };
    let bound_to = hand_over(&name, &MAC, &PHONE);
    let as_secret = seal(&name.0, SECRET, &bound_to, vault.private()).unwrap();
    assert!(refused(opener.open(name, &MAC, &PHONE, &as_secret)));
    let as_hand_over = seal(
        &name.0,
        HAND_OVER,
        &secret(&RECORD, &name, ABOUT),
        TYPED.as_bytes(),
    );
    assert!(refused(vault.open(&RECORD, ABOUT, &as_hand_over.unwrap())));
}

#[test]
fn a_half_that_fits_another_vault_is_refused() {
    let (vault, other) = (Vault::new(), Vault::new());
    let kept = |vault: &Vault| Zeroizing::new(*vault.private());
    assert!(Vault::from_private(vault.name(), kept(&vault)).is_ok());
    let misfit = Vault::from_private(vault.name(), kept(&other));
    assert_eq!(misfit.unwrap_err(), Refused::OtherVault);

    // Handed over by a device that says it is a vault it isn't.
    let opener = Opener::new();
    let liar = Vault {
        name: vault.name(),
        private: kept(&other),
    };
    let sealed = handed(&liar, &opener);
    let opened = opener.open(vault.name(), &MAC, &PHONE, &sealed);
    assert_eq!(opened.unwrap_err(), Refused::OtherVault);
}

#[test]
fn nothing_is_sealed_to_what_is_no_key() {
    let to = |name: &[u8]| VaultName::read(name)?.lock(&RECORD, ABOUT, &key(TYPED));
    // Everything sealed to the last would come out under the same secret.
    for name in [&b"short"[..], &[1; 33], &[0; 32]] {
        assert_eq!(to(name).unwrap_err(), Refused::NotAKey);
        let handed = Vault::new().hand_over(name, &MAC, &PHONE);
        assert_eq!(handed.unwrap_err(), Refused::NotAKey);
    }
}

#[test]
fn nothing_that_opens_is_printed() {
    let (vault, opener) = (Vault::new(), Opener::new());
    let said = format!("{vault:?} {opener:?} {:?}", key(TYPED));
    assert_eq!(said, "Vault Opener Key");
}

/// Sealed by CryptoKit from the README's words, not by this crate. These must
/// open for as long as anybody has a secret saved.
#[test]
fn what_was_sealed_before_opens() {
    let bytes = |hex: &str| -> Vec<u8> {
        let pairs = (0..hex.len()).step_by(2);
        let byte = |at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap();
        pairs.map(byte).collect()
    };
    let name = "7a1a4e709bf085ac494aba0469b9b1eda0ab1f78b16aabb79ffeda90623e8522";
    let name = VaultName::read(&bytes(name)).unwrap();
    let vault = Vault::from_private(name, Zeroizing::new([0x41; 32])).unwrap();
    let locked = bytes(
        "93db99ec35aee8b8ed41d25c881906c55cfcad4ff68000c5f139e5c145ce3a15\
         f2b01de6015548300a3dd8531e10289cd916ca4b45819d8249816f5dc1",
    );
    let opened = vault.open(&RECORD, ABOUT, &locked).unwrap();
    assert_eq!(opened.as_bytes(), TYPED.as_bytes());

    let public = "132c442be010fbd57e72603328aa76e71fccc1503aae219327d14d9c9993f472";
    let opener = Opener {
        public: bytes(public).try_into().unwrap(),
        private: Zeroizing::new([0x42; 32]),
    };
    let sealed = bytes(
        "70cefbd942bb078f57957ffd6e68fe5ed3361e8a6e31538924f0b051b0608814\
         ce2984e88841492973c214c03e6cdfdc28deed3b98dc28d34280db5450eec216\
         25e096181c628c0f6a928143c0e60ff8",
    );
    let handed = opener.open(name, &MAC, &PHONE, &sealed).unwrap();
    assert_eq!(handed.private(), &[0x41; 32]);
}

/// What a value of the shared list may hold at most, and more than either
/// part of a record may so be.
const LARGEST: usize = 64 << 10;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever it is called and says of itself, a secret opens, and no longer
    /// does once a byte of the record is another.
    #[test]
    fn any_secret_opens_until_a_byte_is_changed(
        id: Id,
        about in prop_oneof![
            prop::collection::vec(any::<u8>(), 0..300),
            prop::collection::vec(any::<u8>(), LARGEST - 9..=LARGEST),
        ],
        typed in prop_oneof!["\\PC{0,80}", Just("k".repeat(LARGEST))],
        at: prop::sample::Index,
        flip in 1..=u8::MAX,
    ) {
        let vault = Vault::new();
        let locked = vault.name().lock(&id, &about, &key(&typed)).unwrap();
        let opened = vault.open(&id, &about, &locked).unwrap();
        prop_assert_eq!(opened.as_bytes(), typed.as_bytes());

        let mut record = [&id[..], &about, &locked].concat();
        let changed = at.index(record.len());
        record[changed] ^= flip;
        let (id, rest) = record.split_first_chunk().unwrap();
        let (about, locked) = rest.split_at(about.len());
        prop_assert!(refused(vault.open(id, about, locked)));
    }

    #[test]
    fn bytes_that_were_never_sealed_are_refused(
        sealed in prop::collection::vec(any::<u8>(), 0..200),
    ) {
        let name = Vault::new().name();
        prop_assert!(refused(Vault::new().open(&RECORD, ABOUT, &sealed)));
        prop_assert!(refused(Opener::new().open(name, &MAC, &PHONE, &sealed)));
    }
}
