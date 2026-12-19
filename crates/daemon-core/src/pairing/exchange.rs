//! The pairing exchange's arithmetic: the asker's commitment, the number
//! both people compare, and an invitation's proofs. Every function is pure
//! and uses hashes only: there is no secret in an ask with a number, so a
//! recording of one gives nothing away, now or later.
//!
//! What is hashed is each message's fields, each behind its length, and not
//! its encoding, so a field a later build adds does not change the number
//! an older one shows.

use aws_lc_rs::{digest, hmac};
use serde::{Deserialize, Serialize};

/// The bytes of a nonce, a commitment and an invitation's secret.
pub(crate) const RANDOM_LEN: usize = 32;

const TRANSCRIPT: &[u8] = b"amux-pair-1";
const NUMBER: &[u8] = b"number";
const ASK_PROOF: &[u8] = b"amux-pair-1 invitation ask";
const ANSWER_PROOF: &[u8] = b"amux-pair-1 invitation answer";

/// What the asker sends before it has seen the other side's nonce, so it
/// cannot choose its own to make two numbers match.
pub(crate) fn commitment(nonce: &[u8]) -> Vec<u8> {
    digest::digest(&digest::SHA256, nonce).as_ref().to_vec()
}

/// The six digits both sides show. Three messages go into it: were one
/// changed on the way, the two sides would show different numbers.
pub(crate) fn number(ask: &wire::PairAsk, answer: &wire::PairAnswer, nonce: &[u8]) -> u32 {
    let mut transcript = digest::Context::new(&digest::SHA256);
    transcript.update(TRANSCRIPT);
    for part in [&ask_bytes(ask), &answer_bytes(answer), nonce] {
        let mut sized = Vec::new();
        put(&mut sized, part);
        transcript.update(&sized);
    }
    let mut number = digest::Context::new(&digest::SHA256);
    number.update(NUMBER);
    number.update(transcript.finish().as_ref());
    let number = number.finish();
    let first = number.as_ref()[..8].try_into().expect("eight bytes");
    (u64::from_be_bytes(first) % 1_000_000) as u32
}

/// The asker's proof that it holds an invitation's secret.
pub(crate) fn prove_ask(secret: &[u8], ask: &wire::PairAsk) -> Vec<u8> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    hmac::sign(&key, &ask_proof_bytes(ask)).as_ref().to_vec()
}

/// Whether `ask` carries a proof that its sender holds `secret`.
pub(crate) fn ask_proved(secret: &[u8], ask: &wire::PairAsk) -> bool {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    hmac::verify(&key, &ask_proof_bytes(ask), ask.invitation_proof()).is_ok()
}

/// The inviting side's proof that it holds the secret too, over the whole
/// ask and its own half of the exchange.
pub(crate) fn prove_answer(
    secret: &[u8],
    ask: &wire::PairAsk,
    answer: &wire::PairAnswer,
) -> Vec<u8> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    hmac::sign(&key, &answer_proof_bytes(ask, answer))
        .as_ref()
        .to_vec()
}

/// Whether `answer` carries a proof that its sender holds `secret`.
pub(crate) fn answer_proved(secret: &[u8], ask: &wire::PairAsk, answer: &wire::PairAnswer) -> bool {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    hmac::verify(
        &key,
        &answer_proof_bytes(ask, answer),
        answer.invitation_proof(),
    )
    .is_ok()
}

fn put(out: &mut Vec<u8>, part: &[u8]) {
    out.extend_from_slice(&(part.len() as u64).to_be_bytes());
    out.extend_from_slice(part);
}

fn identity_bytes(identity: Option<&wire::PairingIdentity>) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(identity) = identity {
        put(&mut out, &identity.host_id);
        put(&mut out, &identity.pubkey);
        put(&mut out, identity.name.as_bytes());
        put(&mut out, &identity.platform.to_be_bytes());
    }
    out
}

fn ask_bytes(ask: &wire::PairAsk) -> Vec<u8> {
    let mut out = Vec::new();
    put(&mut out, &identity_bytes(ask.identity.as_ref()));
    put(&mut out, &ask.commitment);
    put(&mut out, ask.invitation_proof());
    out
}

fn answer_bytes(answer: &wire::PairAnswer) -> Vec<u8> {
    let mut out = Vec::new();
    put(&mut out, &identity_bytes(answer.identity.as_ref()));
    put(&mut out, &answer.nonce);
    put(&mut out, answer.invitation_proof());
    out
}

fn ask_proof_bytes(ask: &wire::PairAsk) -> Vec<u8> {
    let mut out = ASK_PROOF.to_vec();
    put(&mut out, &identity_bytes(ask.identity.as_ref()));
    put(&mut out, &ask.commitment);
    out
}

fn answer_proof_bytes(ask: &wire::PairAsk, answer: &wire::PairAnswer) -> Vec<u8> {
    let mut out = ANSWER_PROOF.to_vec();
    put(&mut out, &ask_bytes(ask));
    put(&mut out, &identity_bytes(answer.identity.as_ref()));
    put(&mut out, &answer.nonce);
    out
}

/// The core's randomness: a seed the driver hands over as
/// [`Input::Entropy`](crate::Input::Entropy), stretched by counting. Each
/// draw is SHA-512 of the seed and the draw's number, so a run is a
/// function of its inputs and no two draws repeat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Entropy {
    seed: Option<[u8; 32]>,
    drawn: u64,
}

impl Entropy {
    /// Mixes `fresh` into the seed.
    pub(crate) fn add(&mut self, fresh: [u8; 32]) {
        let mut ctx = digest::Context::new(&digest::SHA256);
        ctx.update(&self.seed.unwrap_or_default());
        ctx.update(&fresh);
        let mut seed = [0_u8; 32];
        seed.copy_from_slice(ctx.finish().as_ref());
        self.seed = Some(seed);
    }

    /// 64 random bytes; none before any entropy arrived.
    pub(crate) fn draw(&mut self) -> Option<[u8; 64]> {
        let seed = self.seed?;
        self.drawn += 1;
        let mut ctx = digest::Context::new(&digest::SHA512);
        ctx.update(&seed);
        ctx.update(&self.drawn.to_be_bytes());
        let mut out = [0_u8; 64];
        out.copy_from_slice(ctx.finish().as_ref());
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(name: &str) -> Option<wire::PairingIdentity> {
        Some(wire::PairingIdentity {
            host_id: vec![1; 16],
            pubkey: vec![2; 1952],
            name: name.into(),
            platform: wire::Platform::Macos as i32,
        })
    }

    fn exchange() -> (wire::PairAsk, wire::PairAnswer, Vec<u8>) {
        let nonce = vec![3; RANDOM_LEN];
        let ask = wire::PairAsk {
            identity: identity("laptop"),
            commitment: commitment(&nonce),
            invitation_proof: None,
        };
        let answer = wire::PairAnswer {
            identity: identity("studio"),
            nonce: vec![4; RANDOM_LEN],
            invitation_proof: None,
        };
        (ask, answer, nonce)
    }

    #[test]
    fn every_byte_of_the_three_messages_moves_the_number() {
        let (ask, answer, nonce) = exchange();
        let shown = number(&ask, &answer, &nonce);
        assert_eq!(shown, number(&ask, &answer, &nonce));
        assert!(shown < 1_000_000);

        let changed = |change: &dyn Fn(&mut wire::PairAsk, &mut wire::PairAnswer, &mut Vec<u8>)| {
            let (mut ask, mut answer, mut nonce) = exchange();
            change(&mut ask, &mut answer, &mut nonce);
            number(&ask, &answer, &nonce)
        };
        let numbers = [
            changed(&|ask, _, _| ask.identity.as_mut().unwrap().pubkey[0] ^= 1),
            changed(&|ask, _, _| ask.identity.as_mut().unwrap().host_id[0] ^= 1),
            changed(&|ask, _, _| ask.identity.as_mut().unwrap().name.push('!')),
            changed(&|ask, _, _| ask.commitment[0] ^= 1),
            changed(&|_, answer, _| answer.identity.as_mut().unwrap().pubkey[0] ^= 1),
            changed(&|_, answer, _| answer.nonce[0] ^= 1),
            changed(&|_, _, nonce| nonce[0] ^= 1),
        ];
        assert!(numbers.iter().all(|number| *number != shown), "{numbers:?}");
    }

    #[test]
    fn a_proof_holds_for_its_own_secret_and_its_own_messages() {
        let (mut ask, mut answer, _) = exchange();
        ask.invitation_proof = Some(prove_ask(&[7; RANDOM_LEN], &ask));
        assert!(ask_proved(&[7; RANDOM_LEN], &ask));
        assert!(!ask_proved(&[8; RANDOM_LEN], &ask));

        answer.invitation_proof = Some(prove_answer(&[7; RANDOM_LEN], &ask, &answer));
        assert!(answer_proved(&[7; RANDOM_LEN], &ask, &answer));
        assert!(!answer_proved(&[8; RANDOM_LEN], &ask, &answer));

        let mut swapped = ask.clone();
        swapped.identity.as_mut().unwrap().pubkey[0] ^= 1;
        assert!(!ask_proved(&[7; RANDOM_LEN], &swapped));
        assert!(!answer_proved(&[7; RANDOM_LEN], &swapped, &answer));
        // One side's proof is no proof from the other.
        answer.invitation_proof = ask.invitation_proof.clone();
        assert!(!answer_proved(&[7; RANDOM_LEN], &ask, &answer));
    }

    #[test]
    fn entropy_draws_nothing_before_a_seed_and_never_the_same_twice() {
        let mut entropy = Entropy::default();
        assert_eq!(entropy.draw(), None);
        entropy.add([7; 32]);
        let first = entropy.draw().unwrap();
        assert_ne!(entropy.draw().unwrap(), first);
    }

    /// Strings builds of different versions hash together during pairing and
    /// no protobuf schema holds, so `just proto-compat` cannot see them.
    #[test]
    fn the_strings_outside_protobuf_have_not_changed() {
        assert_eq!(TRANSCRIPT, b"amux-pair-1");
        assert_eq!(NUMBER, b"number");
        assert_eq!(ASK_PROOF, b"amux-pair-1 invitation ask");
        assert_eq!(ANSWER_PROOF, b"amux-pair-1 invitation answer");
    }
}
